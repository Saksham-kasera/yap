//! Native Win32 layered Apple Dynamic Island (and optional Bottom Pill) overlay.
//!
//! Architecture & hard-target invariants:
//! - Authentic Apple Dynamic Island craft: 100% opaque `#000000` obsidian core, whisper-thin
//!   specular hardware rim, mathematically concentric leading circular badges (`28pt` standard),
//!   bold 7-bar Voice Memos waveform, and native Windows 11 `Segoe UI Variable Text` / `Segoe UI`
//!   Semibold typography with fixed-width tabular numerals (zero horizontal jitter).
//! - Strictly ZERO WebView2 (`tiny-skia` + Win32 GDI text mask -> Win32 `UpdateLayeredWindow`).
//! - Strictly ZERO focus stealing (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST |
//!   WS_EX_LAYERED | WS_EX_TRANSPARENT`, `WM_MOUSEACTIVATE => MA_NOACTIVATE`, `SW_SHOWNOACTIVATE`).
//! - Strictly `0.00%` idle CPU: 16 ms `SetTimer` runs ONLY while visible/animating and is
//!   stopped (`KillTimer` + `SW_HIDE` + drop cached DIB) the moment the island settles hidden.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, SpreadMode, Stroke, Transform,
};
use yap_core::config::OverlayStyle;
use yap_core::notch::{
    concentric_inner_radius, format_elapsed_timer, NotchFrameSnapshot, NotchPalette,
    NotchVisualState, Rgba8, OVERLAY_MAX_CAPSULE_HEIGHT_LOGICAL, OVERLAY_MAX_CAPSULE_WIDTH_LOGICAL,
    OVERLAY_SHADOW_PADDING_LOGICAL, WAVEFORM_BAR_COUNT,
};
use yap_core::traits::YapError;

const KAPPA: f32 = 0.552_284_8;

/// Grayscale anti-aliased coverage mask produced by native Win32 GDI font rasterization.
#[derive(Debug, Clone)]
pub struct TextMask {
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

fn clamp_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.5, 5.0)
    } else {
        1.0
    }
}

fn color_from_rgba8(c: Rgba8, alpha_mul: f32) -> Color {
    let a = ((f32::from(c.a) / 255.0) * alpha_mul).clamp(0.0, 1.0);
    Color::from_rgba(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        a,
    )
    .unwrap_or(Color::TRANSPARENT)
}

fn solid_paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    paint
}

fn build_rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let k = r * KAPPA;
    let right = x + w;
    let bottom = y + h;

    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(right - r, y);
    pb.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    pb.line_to(right, bottom - r);
    pb.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    pb.line_to(x + r, bottom);
    pb.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, color: Color) {
    if radius <= 0.1 || color.alpha() <= 0.001 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        let paint = solid_paint(color);
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Composites a grayscale GDI `TextMask` onto a premultiplied-RGBA `tiny-skia` `Pixmap`
/// using Porter-Duff `source-over` with zero color fringing.
fn composite_text_mask(
    pixmap: &mut Pixmap,
    mask: &TextMask,
    dst_x: i32,
    dst_y: i32,
    color: Rgba8,
    alpha_mul: f32,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let base_alpha = (f32::from(color.a) / 255.0) * alpha_mul.clamp(0.0, 1.0);
    if base_alpha <= 0.001 {
        return;
    }

    let sr = f32::from(color.r);
    let sg = f32::from(color.g);
    let sb = f32::from(color.b);
    let pixels = pixmap.data_mut();

    for my in 0..mask.height as i32 {
        let py = dst_y + my;
        if py < 0 || py >= ph {
            continue;
        }
        let mask_row = (my as usize) * (mask.width as usize);
        let pix_row = (py as usize) * (pw as usize) * 4;

        for mx in 0..mask.width as i32 {
            let px = dst_x + mx;
            if px < 0 || px >= pw {
                continue;
            }
            let cov = mask.coverage[mask_row + mx as usize];
            if cov == 0 {
                continue;
            }

            let sa = (f32::from(cov) / 255.0) * base_alpha;
            let inv_sa = 1.0 - sa;
            let o = pix_row + (px as usize) * 4;

            let out_r = (sr * sa + f32::from(pixels[o]) * inv_sa)
                .round()
                .clamp(0.0, 255.0) as u8;
            let out_g = (sg * sa + f32::from(pixels[o + 1]) * inv_sa)
                .round()
                .clamp(0.0, 255.0) as u8;
            let out_b = (sb * sa + f32::from(pixels[o + 2]) * inv_sa)
                .round()
                .clamp(0.0, 255.0) as u8;
            let out_a = (255.0 * sa + f32::from(pixels[o + 3]) * inv_sa)
                .round()
                .clamp(0.0, 255.0) as u8;

            pixels[o] = out_r;
            pixels[o + 1] = out_g;
            pixels[o + 2] = out_b;
            pixels[o + 3] = out_a;
        }
    }
}

/// Enables Per-Monitor V2 DPI awareness for the current process so Windows 11 DWM never
/// stretches or blurs the native layered overlay on 125%/150%/200% displays.
///
/// Safe and idempotent: ignores `ERROR_ACCESS_DENIED` if DPI awareness was already locked
/// by an application manifest or earlier call.
pub fn enable_per_monitor_dpi_awareness() {
    #[cfg(windows)]
    win_impl::enable_process_per_monitor_v2();
}

/// Rasterizes crisp 2x-supersampled anti-aliased `Segoe UI Variable Text` (fallback `Segoe UI`)
/// Semibold text into a grayscale alpha mask for compositing onto a `tiny-skia` `Pixmap`.
#[must_use]
pub fn rasterize_text_mask(text: &str, font_px: f32) -> Option<TextMask> {
    if text.is_empty() || !font_px.is_finite() || font_px <= 1.0 {
        return None;
    }
    #[cfg(windows)]
    {
        win_impl::rasterize_gdi_text_mask(text, font_px)
    }
    #[cfg(not(windows))]
    {
        let _ = (text, font_px);
        None
    }
}

fn tabular_cell_metrics(font_px: f32) -> (f32, f32) {
    let px = font_px.clamp(8.0, 72.0);
    let digit_w = rasterize_text_mask("0", px)
        .map(|m| m.width as f32)
        .unwrap_or(px * 0.56)
        .max(
            rasterize_text_mask("8", px)
                .map(|m| m.width as f32)
                .unwrap_or(px * 0.56),
        );
    let colon_w = rasterize_text_mask(":", px)
        .map(|m| (m.width as f32).max(px * 0.28))
        .unwrap_or(px * 0.28);
    (digit_w, colon_w)
}

/// Computes the exact fixed tabular pixel width of a timer string (e.g., `"0:04"`) so digits
/// never jitter horizontally as seconds tick.
#[must_use]
pub fn measure_tabular_timer_width(timer: &str, font_px: f32) -> f32 {
    if timer.is_empty() || !font_px.is_finite() || font_px <= 1.0 {
        return 0.0;
    }
    let (digit_w, colon_w) = tabular_cell_metrics(font_px);
    timer
        .chars()
        .map(|ch| if ch == ':' { colon_w } else { digit_w })
        .sum()
}

/// Draws a live timer string using fixed-width tabular digit cells (`.monospacedDigit()`),
/// right-aligned to `right_x` and optically centered on `center_y`.
fn draw_tabular_timer(
    pixmap: &mut Pixmap,
    timer: &str,
    right_x: f32,
    center_y: f32,
    font_px: f32,
    color: Rgba8,
    opacity: f32,
) -> f32 {
    let (digit_w, colon_w) = tabular_cell_metrics(font_px);
    let total_w: f32 = timer
        .chars()
        .map(|ch| if ch == ':' { colon_w } else { digit_w })
        .sum();
    let mut cursor_x = right_x - total_w;
    let mut buf = [0u8; 4];

    for ch in timer.chars() {
        let cell_w = if ch == ':' { colon_w } else { digit_w };
        let s = ch.encode_utf8(&mut buf);
        if let Some(mask) = rasterize_text_mask(s, font_px) {
            let draw_x = (cursor_x + (cell_w - mask.width as f32) * 0.5).round() as i32;
            let draw_y = (center_y - (mask.height as f32) * 0.5 - 0.4).round() as i32;
            composite_text_mask(pixmap, &mask, draw_x, draw_y, color, opacity);
        }
        cursor_x += cell_w;
    }

    right_x - total_w
}

/// Renders a single anti-aliased premultiplied-RGBA frame of Yap's Apple Dynamic Island /
/// Bottom Pill using `tiny-skia` + native GDI text masks at DPI `scale`.
#[must_use]
pub fn render_notch_frame(
    snapshot: &NotchFrameSnapshot,
    style: OverlayStyle,
    scale: f32,
) -> Pixmap {
    let s = clamp_scale(scale);
    let surface_w = ((OVERLAY_MAX_CAPSULE_WIDTH_LOGICAL + 2.0 * OVERLAY_SHADOW_PADDING_LOGICAL) * s)
        .round()
        .max(16.0) as u32;
    let surface_h = ((OVERLAY_MAX_CAPSULE_HEIGHT_LOGICAL + 2.0 * OVERLAY_SHADOW_PADDING_LOGICAL)
        * s)
        .round()
        .max(16.0) as u32;

    let mut pixmap = Pixmap::new(surface_w, surface_h)
        .expect("surface dimensions are clamped to valid non-zero bounds");

    let opacity = snapshot.opacity.clamp(0.0, 1.0);
    if opacity <= 0.002 || snapshot.render_state == NotchVisualState::Hidden {
        return pixmap;
    }

    let cw = (snapshot.width_px * s)
        .round()
        .clamp((16.0 * s).round(), (surface_w as f32) - (4.0 * s).round());
    let ch = (snapshot.height_px * s)
        .round()
        .clamp((12.0 * s).round(), (surface_h as f32) - (4.0 * s).round());
    let left = ((surface_w as f32 - cw) * 0.5 + snapshot.error_shake_x * s).round();
    let top = ((surface_h as f32 - ch) * 0.5).round();
    let cx = left + cw * 0.5;
    let cy = top + ch * 0.5;
    let outer_r = ch * 0.5;

    // 1. Tight, crisp elevation shadow underneath the hardware island (no hazy rim halo).
    let shadow_bias = match style {
        OverlayStyle::DynamicNotch => 1.0,
        OverlayStyle::BottomPill => 0.80,
    };
    let shadow_layers: [(f32, f32, f32); 4] = [
        (7.0, 4.0 * shadow_bias, 0.045),
        (4.5, 2.8 * shadow_bias, 0.090),
        (2.5, 1.8 * shadow_bias, 0.145),
        (1.0, 0.9 * shadow_bias, 0.210),
    ];
    for (spread, dy, alpha) in shadow_layers {
        let sp = spread * s;
        if let Some(path) = build_rounded_rect(
            left - sp,
            top - sp * 0.45 + dy * s,
            cw + sp * 2.0,
            ch + sp * 1.45,
            outer_r + sp,
        ) {
            let paint = solid_paint(color_from_rgba8(NotchPalette::ISLAND_BG, alpha * opacity));
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // 2. 100% opaque Pure Obsidian Black (#000000) hardware island core + exact 1-physical-px
    //    specular rim inset by 0.5 physical px for razor-sharp Retina edge alignment.
    if let Some(capsule_path) = build_rounded_rect(left, top, cw, ch, outer_r) {
        let fill_paint = solid_paint(color_from_rgba8(NotchPalette::ISLAND_BG, opacity));
        pixmap.fill_path(
            &capsule_path,
            &fill_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    if let Some(rim_path) = build_rounded_rect(
        left + 0.5,
        top + 0.5,
        (cw - 1.0).max(1.0),
        (ch - 1.0).max(1.0),
        (outer_r - 0.5).max(0.5),
    ) {
        let top_rim = color_from_rgba8(NotchPalette::ISLAND_BORDER_TOP, opacity);
        let bottom_rim = color_from_rgba8(NotchPalette::ISLAND_BORDER_BOTTOM, opacity);
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(cx, top + 0.5),
            Point::from_xy(cx, top + ch - 0.5),
            vec![
                GradientStop::new(0.0, top_rim),
                GradientStop::new(1.0, bottom_rim),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let rim_paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            let rim_stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            pixmap.stroke_path(
                &rim_path,
                &rim_paint,
                &rim_stroke,
                Transform::identity(),
                None,
            );
        }
    }

    // 3. Purpose-built Apple Dynamic Island state content with concentric leading continuity.
    let inset = snapshot.render_state.concentric_inset() * s;
    let badge_r = concentric_inner_radius(outer_r, inset).max(5.5 * s);
    let badge_cx = left + inset + badge_r;

    // Fade interior softly during very small collapse frames so glyphs never clip outside the pill.
    let content_alpha = ((cw / (88.0 * s)) - 0.35).clamp(0.0, 1.0) * opacity;
    if content_alpha <= 0.01 {
        return pixmap;
    }

    match snapshot.render_state {
        NotchVisualState::Listening { locked } => {
            draw_listening_island(
                &mut pixmap,
                snapshot,
                left,
                cw,
                ch,
                cy,
                inset,
                badge_cx,
                badge_r,
                s,
                content_alpha,
                locked,
            );
        }
        NotchVisualState::Thinking => {
            draw_thinking_island(
                &mut pixmap,
                snapshot,
                left + cw,
                cy,
                inset,
                badge_cx,
                badge_r,
                s,
                content_alpha,
            );
        }
        NotchVisualState::Done => {
            draw_done_island(
                &mut pixmap,
                snapshot,
                left + cw,
                cy,
                inset,
                badge_cx,
                badge_r,
                s,
                content_alpha,
            );
        }
        NotchVisualState::Error => {
            draw_error_island(
                &mut pixmap,
                snapshot,
                left + cw,
                cy,
                inset,
                badge_cx,
                badge_r,
                s,
                content_alpha,
            );
        }
        NotchVisualState::Hidden => {}
    }

    pixmap
}

#[allow(clippy::too_many_arguments)]
fn draw_listening_island(
    pixmap: &mut Pixmap,
    snapshot: &NotchFrameSnapshot,
    left: f32,
    cw: f32,
    ch: f32,
    cy: f32,
    inset: f32,
    badge_cx: f32,
    badge_r: f32,
    s: f32,
    opacity: f32,
    locked: bool,
) {
    if locked {
        // Leading concentric 30px circle tinted warm Apple Orange (#FF9F0A) with crisp padlock.
        fill_circle(
            pixmap,
            badge_cx,
            cy,
            badge_r,
            color_from_rgba8(NotchPalette::APPLE_ORANGE, 0.20 * opacity),
        );
        if let Some(ring) = PathBuilder::from_circle(badge_cx, cy, badge_r - 0.5 * s) {
            let paint = solid_paint(color_from_rgba8(NotchPalette::APPLE_ORANGE, 0.45 * opacity));
            let stroke = Stroke {
                width: 1.0 * s,
                ..Stroke::default()
            };
            pixmap.stroke_path(&ring, &paint, &stroke, Transform::identity(), None);
        }
        draw_apple_padlock(pixmap, badge_cx, cy, s, NotchPalette::APPLE_ORANGE, opacity);
    } else {
        // Leading concentric 28px badge (#1C1C1E + subtle pulsing Apple Red ring) + crisp mic glyph.
        let pulse = if snapshot.reduced_motion {
            0.45
        } else {
            0.5 + 0.5 * (snapshot.elapsed_secs * 4.2).sin()
        };
        fill_circle(
            pixmap,
            badge_cx,
            cy,
            badge_r,
            color_from_rgba8(NotchPalette::BADGE_SURFACE, opacity),
        );
        fill_circle(
            pixmap,
            badge_cx,
            cy,
            badge_r,
            color_from_rgba8(NotchPalette::APPLE_RED, (0.14 + 0.12 * pulse) * opacity),
        );
        if let Some(ring) = PathBuilder::from_circle(badge_cx, cy, badge_r - 0.5 * s) {
            let paint = solid_paint(color_from_rgba8(
                NotchPalette::APPLE_RED,
                (0.32 + 0.25 * pulse) * opacity,
            ));
            let stroke = Stroke {
                width: 1.05 * s,
                ..Stroke::default()
            };
            pixmap.stroke_path(&ring, &paint, &stroke, Transform::identity(), None);
        }
        draw_apple_microphone(pixmap, badge_cx, cy, s, NotchPalette::APPLE_RED, opacity);
    }

    // Trailing tabular live timer (and subtle "ESC" pill in locked hands-free mode).
    let right_edge = left + cw - inset - 5.0 * s;
    let timer_str = format_elapsed_timer(snapshot.elapsed_secs);
    let timer_font_px = 13.5 * s;

    let trailing_left_x = if locked {
        // Subtle "ESC" pill anchored at the concentric right margin.
        let pill_w = 30.0 * s;
        let pill_h = 18.0 * s;
        let pill_x = right_edge - pill_w + 2.0 * s;
        let pill_y = cy - pill_h * 0.5;
        if let Some(pill_path) = build_rounded_rect(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5) {
            let bg = solid_paint(color_from_rgba8(NotchPalette::BADGE_SURFACE, opacity));
            pixmap.fill_path(
                &pill_path,
                &bg,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            let border = solid_paint(color_from_rgba8(
                NotchPalette::ISLAND_BORDER_TOP,
                1.3 * opacity,
            ));
            let stroke = Stroke {
                width: 0.9 * s,
                ..Stroke::default()
            };
            pixmap.stroke_path(&pill_path, &border, &stroke, Transform::identity(), None);
        }
        if let Some(esc_mask) = rasterize_text_mask("ESC", 9.5 * s) {
            let ex = (pill_x + (pill_w - esc_mask.width as f32) * 0.5).round() as i32;
            let ey = (cy - (esc_mask.height as f32) * 0.5 - 0.3).round() as i32;
            composite_text_mask(
                pixmap,
                &esc_mask,
                ex,
                ey,
                NotchPalette::TEXT_SECONDARY,
                opacity,
            );
        }

        draw_tabular_timer(
            pixmap,
            &timer_str,
            pill_x - 8.0 * s,
            cy,
            timer_font_px,
            NotchPalette::TEXT_PRIMARY,
            opacity,
        )
    } else {
        draw_tabular_timer(
            pixmap,
            &timer_str,
            right_edge,
            cy,
            timer_font_px,
            NotchPalette::TEXT_PRIMARY,
            opacity,
        )
    };

    // Middle: 7 bold, clean, pixel-snapped Apple Voice Memos vertical waveform bars.
    let wave_zone_left = badge_cx + badge_r + 12.0 * s;
    let wave_zone_right = (trailing_left_x - 10.0 * s).max(wave_zone_left + 20.0 * s);
    let zone_w = wave_zone_right - wave_zone_left;
    let desired_wave_w = (76.0 * s).min(zone_w);
    let wave_start_x = wave_zone_left + (zone_w - desired_wave_w) * 0.5;
    let slot = desired_wave_w / (WAVEFORM_BAR_COUNT as f32);
    let bar_w = (slot * 0.44).clamp(3.0 * s, 4.4 * s).round().max(2.0);
    let min_bar_h = (4.6 * s).round().max(4.0);
    let max_bar_h = (ch * 0.58).round().max(min_bar_h + 4.0);

    for (idx, &raw_level) in snapshot.bars.iter().enumerate() {
        let level = raw_level.clamp(0.0, 1.0);
        let bar_h = (min_bar_h + (max_bar_h - min_bar_h) * level).round();
        let bx = (wave_start_x + (idx as f32 + 0.5) * slot - bar_w * 0.5).round();
        let by = (cy - bar_h * 0.5).round();
        let bar_rgb = NotchPalette::waveform_bar_color(level);

        if let Some(bar_path) = build_rounded_rect(bx, by, bar_w, bar_h, bar_w * 0.5) {
            let paint = solid_paint(color_from_rgba8(bar_rgb, (0.86 + 0.14 * level) * opacity));
            pixmap.fill_path(
                &bar_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

fn draw_apple_microphone(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    color: Rgba8,
    opacity: f32,
) {
    let paint = solid_paint(color_from_rgba8(color, opacity));

    // Rounded microphone head capsule.
    let cap_w = 5.4 * s;
    let cap_h = 8.8 * s;
    if let Some(cap) = build_rounded_rect(cx - cap_w * 0.5, cy - 6.3 * s, cap_w, cap_h, cap_w * 0.5)
    {
        pixmap.fill_path(&cap, &paint, FillRule::Winding, Transform::identity(), None);
    }

    // U-shaped cradle + stem + base foot.
    let stroke = Stroke {
        width: 1.55 * s,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let mut cradle = PathBuilder::new();
    let r = 4.9 * s;
    let arc_y = cy - 1.2 * s;
    cradle.move_to(cx - r, arc_y);
    cradle.cubic_to(
        cx - r,
        arc_y + r * 1.12,
        cx + r,
        arc_y + r * 1.12,
        cx + r,
        arc_y,
    );
    if let Some(path) = cradle.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    let mut stand = PathBuilder::new();
    stand.move_to(cx, cy + 3.4 * s);
    stand.line_to(cx, cy + 6.1 * s);
    stand.move_to(cx - 2.8 * s, cy + 6.1 * s);
    stand.line_to(cx + 2.8 * s, cy + 6.1 * s);
    if let Some(path) = stand.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_apple_padlock(pixmap: &mut Pixmap, cx: f32, cy: f32, s: f32, color: Rgba8, opacity: f32) {
    let paint = solid_paint(color_from_rgba8(color, opacity));

    let mut shackle = PathBuilder::new();
    let sw = 3.2 * s;
    shackle.move_to(cx - sw, cy - 0.6 * s);
    shackle.line_to(cx - sw, cy - 3.3 * s);
    shackle.cubic_to(
        cx - sw,
        cy - 6.7 * s,
        cx + sw,
        cy - 6.7 * s,
        cx + sw,
        cy - 3.3 * s,
    );
    shackle.line_to(cx + sw, cy - 0.6 * s);
    if let Some(path) = shackle.finish() {
        let stroke = Stroke {
            width: 1.75 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    if let Some(body) = build_rounded_rect(cx - 5.1 * s, cy - 0.9 * s, 10.2 * s, 7.2 * s, 2.0 * s) {
        pixmap.fill_path(
            &body,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    fill_circle(
        pixmap,
        cx,
        cy + 2.7 * s,
        1.25 * s,
        color_from_rgba8(NotchPalette::ISLAND_BG, opacity),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_thinking_island(
    pixmap: &mut Pixmap,
    snapshot: &NotchFrameSnapshot,
    right_edge: f32,
    cy: f32,
    inset: f32,
    badge_cx: f32,
    badge_r: f32,
    s: f32,
    opacity: f32,
) {
    // Leading concentric 27px circle with subtle track + rotating Apple System Blue (#0A84FF) 270 deg arc.
    fill_circle(
        pixmap,
        badge_cx,
        cy,
        badge_r,
        color_from_rgba8(NotchPalette::BADGE_SURFACE, opacity),
    );

    let ring_r = (badge_r * 0.62).max(5.0 * s);
    if let Some(track) = PathBuilder::from_circle(badge_cx, cy, ring_r) {
        let paint = solid_paint(color_from_rgba8(Rgba8::rgba(255, 255, 255, 36), opacity));
        let stroke = Stroke {
            width: 2.35 * s,
            ..Stroke::default()
        };
        pixmap.stroke_path(&track, &paint, &stroke, Transform::identity(), None);
    }

    let start_angle = if snapshot.reduced_motion {
        -PI * 0.5
    } else {
        snapshot.thinking_phase - PI * 0.5
    };
    let sweep = 1.5 * PI; // 270-degree smooth Apple spinner arc
    let segments = 24usize;
    let mut arc = PathBuilder::new();
    for step in 0..=segments {
        let angle = start_angle + sweep * (step as f32 / segments as f32);
        let x = badge_cx + ring_r * angle.cos();
        let y = cy + ring_r * angle.sin();
        if step == 0 {
            arc.move_to(x, y);
        } else {
            arc.line_to(x, y);
        }
    }
    if let Some(arc_path) = arc.finish() {
        let paint = solid_paint(color_from_rgba8(NotchPalette::APPLE_BLUE, opacity));
        let stroke = Stroke {
            width: 2.35 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&arc_path, &paint, &stroke, Transform::identity(), None);
    }

    draw_trailing_status_label(
        pixmap,
        snapshot.effective_label(),
        badge_cx + badge_r,
        right_edge - inset,
        cy,
        13.5 * s,
        NotchPalette::TEXT_PRIMARY,
        opacity,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_done_island(
    pixmap: &mut Pixmap,
    snapshot: &NotchFrameSnapshot,
    right_edge: f32,
    cy: f32,
    inset: f32,
    badge_cx: f32,
    badge_r: f32,
    s: f32,
    opacity: f32,
) {
    // Leading concentric 27px solid Apple System Green (#30D158) circle + bold white checkmark.
    fill_circle(
        pixmap,
        badge_cx,
        cy,
        badge_r,
        color_from_rgba8(NotchPalette::APPLE_GREEN, opacity),
    );

    let mut check = PathBuilder::new();
    check.move_to(badge_cx - 5.1 * s, cy + 0.3 * s);
    check.line_to(badge_cx - 1.4 * s, cy + 4.1 * s);
    check.line_to(badge_cx + 5.5 * s, cy - 3.9 * s);
    if let Some(path) = check.finish() {
        let paint = solid_paint(color_from_rgba8(Rgba8::rgb(255, 255, 255), opacity));
        let stroke = Stroke {
            width: 2.45 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    draw_trailing_status_label(
        pixmap,
        snapshot.effective_label(),
        badge_cx + badge_r,
        right_edge - inset,
        cy,
        13.5 * s,
        NotchPalette::TEXT_PRIMARY,
        opacity,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_error_island(
    pixmap: &mut Pixmap,
    snapshot: &NotchFrameSnapshot,
    right_edge: f32,
    cy: f32,
    inset: f32,
    badge_cx: f32,
    badge_r: f32,
    s: f32,
    opacity: f32,
) {
    // Leading concentric 27px solid Apple System Red (#FF453A) circle + bold white "!" glyph.
    fill_circle(
        pixmap,
        badge_cx,
        cy,
        badge_r,
        color_from_rgba8(NotchPalette::APPLE_RED, opacity),
    );

    let mut bar = PathBuilder::new();
    bar.move_to(badge_cx, cy - 5.2 * s);
    bar.line_to(badge_cx, cy + 0.8 * s);
    if let Some(path) = bar.finish() {
        let paint = solid_paint(color_from_rgba8(Rgba8::rgb(255, 255, 255), opacity));
        let stroke = Stroke {
            width: 2.5 * s,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    fill_circle(
        pixmap,
        badge_cx,
        cy + 4.7 * s,
        1.5 * s,
        color_from_rgba8(Rgba8::rgb(255, 255, 255), opacity),
    );

    draw_trailing_status_label(
        pixmap,
        snapshot.effective_label(),
        badge_cx + badge_r,
        right_edge - inset,
        cy,
        13.5 * s,
        NotchPalette::TEXT_PRIMARY,
        opacity,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_trailing_status_label(
    pixmap: &mut Pixmap,
    label: &str,
    zone_left: f32,
    zone_right: f32,
    center_y: f32,
    font_px: f32,
    color: Rgba8,
    opacity: f32,
) {
    if label.is_empty() {
        return;
    }
    if let Some(mask) = rasterize_text_mask(label, font_px) {
        let avail_w = (zone_right - zone_left).max(0.0);
        let draw_x = (zone_left + (avail_w - mask.width as f32) * 0.5 - 1.0).round() as i32;
        let draw_y = (center_y - (mask.height as f32) * 0.5 - 0.5).round() as i32;
        composite_text_mask(pixmap, &mask, draw_x, draw_y, color, opacity);
    }
}

/// Converts premultiplied RGBA pixels from `tiny-skia` into premultiplied BGRA pixels for
/// Win32 `UpdateLayeredWindow` (`AC_SRC_ALPHA`).
pub fn rgba_premultiplied_to_bgra(src_rgba: &[u8], dst_bgra: &mut [u8]) {
    let pixel_count = (src_rgba.len().min(dst_bgra.len())) / 4;
    for i in 0..pixel_count {
        let o = i * 4;
        dst_bgra[o] = src_rgba[o + 2]; // B
        dst_bgra[o + 1] = src_rgba[o + 1]; // G
        dst_bgra[o + 2] = src_rgba[o]; // R
        dst_bgra[o + 3] = src_rgba[o + 3]; // A
    }
}

#[derive(Debug, Clone, Copy)]
enum OverlayCommand {
    SetState {
        state: NotchVisualState,
        label: Option<&'static str>,
    },
    SetStyle(OverlayStyle),
    PreviewDemo,
    Shutdown,
}

struct SharedOverlayQueue {
    commands: Mutex<VecDeque<OverlayCommand>>,
    pending_rms_bits: AtomicU32,
    hwnd_raw: AtomicIsize,
}

impl SharedOverlayQueue {
    fn new() -> Self {
        Self {
            commands: Mutex::new(VecDeque::with_capacity(16)),
            pending_rms_bits: AtomicU32::new(0.0f32.to_bits()),
            hwnd_raw: AtomicIsize::new(0),
        }
    }

    fn push_command(&self, cmd: OverlayCommand) {
        if let Ok(mut queue) = self.commands.lock() {
            if queue.len() >= 64 {
                queue.pop_front();
            }
            queue.push_back(cmd);
        }
        #[cfg(windows)]
        win_impl::wake_overlay_window(self.hwnd_raw.load(Ordering::Acquire));
    }

    /// Lock-free, allocation-free, zero-syscall peak RMS update safe for real-time audio callbacks.
    fn push_rms(&self, rms: f32) {
        if !rms.is_finite() || rms <= 0.0 {
            return;
        }
        let mut current = self.pending_rms_bits.load(Ordering::Relaxed);
        loop {
            let current_val = f32::from_bits(current);
            if rms <= current_val {
                break;
            }
            match self.pending_rms_bits.compare_exchange_weak(
                current,
                rms.to_bits(),
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
    }

    #[cfg(windows)]
    fn take_rms(&self) -> f32 {
        let bits = self
            .pending_rms_bits
            .swap(0.0f32.to_bits(), Ordering::AcqRel);
        f32::from_bits(bits)
    }
}

/// Thread-safe, lock-free-RMS handle for driving the native Dynamic Island overlay from any thread.
#[derive(Clone)]
pub struct NotchOverlayHandle {
    shared: Arc<SharedOverlayQueue>,
}

impl std::fmt::Debug for NotchOverlayHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotchOverlayHandle").finish()
    }
}

impl NotchOverlayHandle {
    pub fn show_listening(&self, locked: bool) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Listening { locked },
            label: None,
        });
    }

    /// Lock-free RMS amplitude feed (`0.0..=1.0`), safe to call directly from the WASAPI callback.
    pub fn push_rms(&self, rms: f32) {
        self.shared.push_rms(rms);
    }

    pub fn show_thinking(&self) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Thinking,
            label: None,
        });
    }

    pub fn show_done(&self) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Done,
            label: None,
        });
    }

    /// Displays the green Done island with a short custom status label (e.g., `"Copied"`).
    pub fn show_done_with_label(&self, label: &'static str) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Done,
            label: Some(label),
        });
    }

    pub fn show_error(&self) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Error,
            label: None,
        });
    }

    /// Displays the red Error island with a short custom status label (e.g., `"Blocked"`, `"No Mic"`).
    pub fn show_error_with_label(&self, label: &'static str) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Error,
            label: Some(label),
        });
    }

    pub fn hide(&self) {
        self.shared.push_command(OverlayCommand::SetState {
            state: NotchVisualState::Hidden,
            label: None,
        });
    }

    pub fn set_style(&self, style: OverlayStyle) {
        self.shared.push_command(OverlayCommand::SetStyle(style));
    }

    /// Runs a ~4.2 s smooth Apple Dynamic Island showcase (`Listening` -> `Locked` -> `Thinking`
    /// -> `Done` -> critically-damped collapse to `Hidden`).
    pub fn preview_demo(&self) {
        self.shared.push_command(OverlayCommand::PreviewDemo);
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc::sync_channel;
    use std::thread::{self, JoinHandle};
    use std::time::Instant;

    use windows::core::{w, BOOL, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GetMonitorInfoW,
        GetTextExtentPoint32W, GetTextFaceW, MonitorFromPoint, MonitorFromWindow, SelectObject,
        SetBkMode, SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
        DEFAULT_PITCH, DIB_RGB_COLORS, FF_SWISS, FW_SEMIBOLD, HBITMAP, HDC, HFONT, HGDIOBJ,
        HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_TT_PRECIS, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        GetDpiForMonitor, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
        GetForegroundWindow, GetMessageW, GetWindowLongPtrW, KillTimer, PostMessageW,
        PostQuitMessage, RegisterClassW, SetTimer, SetWindowLongPtrW, ShowWindow,
        SystemParametersInfoW, TranslateMessage, UnregisterClassW, UpdateLayeredWindow,
        GWLP_USERDATA, HTTRANSPARENT, MA_NOACTIVATE, MSG, SPI_GETCLIENTAREAANIMATION, SW_HIDE,
        SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use yap_core::notch::{compute_overlay_rect, MonitorBounds, NotchAnimator, ScreenRect};

    const WM_APP_COMMAND: u32 = WM_APP + 1;
    const ANIMATION_TIMER_ID: usize = 1;
    const FRAME_INTERVAL_MS: u32 = 16;

    static OVERLAY_CLASS_COUNTER: AtomicU64 = AtomicU64::new(1);

    pub(super) fn enable_process_per_monitor_v2() {
        // SAFETY: Declaring Per-Monitor V2 DPI awareness prevents Windows DWM bitmap stretching
        // on 125%/150%/200% scaled displays. Harmlessly returns `ERROR_ACCESS_DENIED` if already set.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }

    pub(super) fn wake_overlay_window(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            let hwnd = HWND(hwnd_raw as *mut c_void);
            // SAFETY: Posting an application message to our overlay HWND is thread-safe.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_COMMAND, WPARAM(0), LPARAM(0)) };
        }
    }

    struct FontGuard(HFONT);

    impl Drop for FontGuard {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                // SAFETY: `self.0` is an owned GDI font created by `CreateFontW`.
                let _ = unsafe { DeleteObject(HGDIOBJ(self.0 .0)) };
            }
        }
    }

    fn create_ui_font(font_px: f32) -> Option<FontGuard> {
        let height = -(font_px.round().clamp(8.0, 144.0) as i32);
        let pitch_family = (DEFAULT_PITCH.0 | FF_SWISS.0) as u32;

        let make_font = |face: PCWSTR| -> HFONT {
            // SAFETY: Creates a grayscale-antialiased Semibold GDI font (zero ClearType fringing).
            unsafe {
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    FW_SEMIBOLD.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_TT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    pitch_family,
                    face,
                )
            }
        };

        // Prefer Windows 11 `Segoe UI Variable Text`, falling back cleanly to `Segoe UI`.
        let primary = make_font(w!("Segoe UI Variable Text"));
        if !primary.0.is_null() {
            let guard = FontGuard(primary);
            let check_dc = unsafe { CreateCompatibleDC(None) };
            if !check_dc.0.is_null() {
                let prev = unsafe { SelectObject(check_dc, HGDIOBJ(guard.0 .0)) };
                let mut face_buf = [0u16; 64];
                let len = unsafe { GetTextFaceW(check_dc, Some(&mut face_buf)) } as usize;
                unsafe {
                    let _ = SelectObject(check_dc, prev);
                    let _ = DeleteDC(check_dc);
                }
                let actual = String::from_utf16_lossy(&face_buf[..len.saturating_sub(1)]);
                if actual.starts_with("Segoe UI") {
                    return Some(guard);
                }
            } else {
                return Some(guard);
            }
        }

        let fallback = make_font(w!("Segoe UI"));
        if !fallback.0.is_null() {
            Some(FontGuard(fallback))
        } else {
            None
        }
    }

    pub(super) fn rasterize_gdi_text_mask(text: &str, font_px: f32) -> Option<TextMask> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return None;
        }

        // 2x supersampled GDI rasterization + 2x2 box downsample + perceptual crispness curve
        // yields razor-sharp Retina-quality small labels/digits with zero ClearType color fringes.
        let hi_font_px = (font_px * 2.0).clamp(16.0, 144.0);
        let font = create_ui_font(hi_font_px)?;
        let measure_dc = unsafe { CreateCompatibleDC(None) };
        if measure_dc.0.is_null() {
            return None;
        }
        let prev_font = unsafe { SelectObject(measure_dc, HGDIOBJ(font.0 .0)) };
        let mut extent = SIZE::default();
        let measured = unsafe { GetTextExtentPoint32W(measure_dc, &wide, &mut extent) }.as_bool();
        unsafe {
            let _ = SelectObject(measure_dc, prev_font);
            let _ = DeleteDC(measure_dc);
        }
        if !measured || extent.cx <= 0 || extent.cy <= 0 {
            return None;
        }

        let pad_x = 4u32;
        let pad_y = 2u32;
        let hi_w = ((extent.cx as u32) + pad_x * 2).next_multiple_of(2);
        let hi_h = ((extent.cy as u32) + pad_y * 2).next_multiple_of(2);
        let mut dib = DibSurface::new(hi_w, hi_h)?;
        dib.slice_mut().fill(0);

        // SAFETY: Renders white antialiased glyphs on pure black 2x DIB; RGB intensity = exact alpha mask.
        unsafe {
            let old_font = SelectObject(dib.hdc, HGDIOBJ(font.0 .0));
            let _ = SetBkMode(dib.hdc, TRANSPARENT);
            let _ = SetTextColor(dib.hdc, COLORREF(0x00FF_FFFF));
            let _ = TextOutW(dib.hdc, pad_x as i32, pad_y as i32, &wide);
            let _ = SelectObject(dib.hdc, old_font);
        }

        let out_w = (hi_w / 2).max(1);
        let out_h = (hi_h / 2).max(1);
        let raw = dib.slice_mut();
        let stride = (hi_w as usize) * 4;
        let mut coverage = Vec::with_capacity((out_w as usize) * (out_h as usize));

        let sample_luma = |row: usize, col: usize| -> f32 {
            let o = row * stride + col * 4;
            let lum = raw[o].max(raw[o + 1]).max(raw[o + 2]);
            f32::from(lum)
        };

        for y in 0..out_h as usize {
            let r0 = y * 2;
            let r1 = r0 + 1;
            for x in 0..out_w as usize {
                let c0 = x * 2;
                let c1 = c0 + 1;
                let avg = (sample_luma(r0, c0)
                    + sample_luma(r0, c1)
                    + sample_luma(r1, c0)
                    + sample_luma(r1, c1))
                    / (4.0 * 255.0);
                let crisp = if avg <= 0.0 {
                    0
                } else {
                    (avg.powf(0.85) * 255.0).round().clamp(0.0, 255.0) as u8
                };
                coverage.push(crisp);
            }
        }

        Some(TextMask {
            width: out_w,
            height: out_h,
            coverage,
        })
    }

    /// Reusable top-down 32-bit premultiplied BGRA DIB section dropped immediately when idle.
    struct DibSurface {
        hdc: HDC,
        bitmap: HBITMAP,
        old_obj: HGDIOBJ,
        bits: *mut u8,
        width: u32,
        height: u32,
    }

    impl DibSurface {
        fn new(width: u32, height: u32) -> Option<Self> {
            // SAFETY: Creates a memory DC compatible with the screen.
            let hdc = unsafe { CreateCompatibleDC(None) };
            if hdc.0.is_null() {
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // Top-down DIB matching tiny-skia row order.
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits_ptr: *mut c_void = ptr::null_mut();
            // SAFETY: Allocates a 32-bit BGRA DIB section owned by this struct.
            let bitmap = match unsafe {
                CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            } {
                Ok(bmp) if !bmp.0.is_null() && !bits_ptr.is_null() => bmp,
                _ => {
                    let _ = unsafe { DeleteDC(hdc) };
                    return None;
                }
            };

            // SAFETY: Selects our DIB into the memory DC and saves the previous GDI object.
            let old_obj = unsafe { SelectObject(hdc, HGDIOBJ(bitmap.0)) };
            Some(Self {
                hdc,
                bitmap,
                old_obj,
                bits: bits_ptr.cast::<u8>(),
                width,
                height,
            })
        }

        fn slice_mut(&mut self) -> &mut [u8] {
            let len = (self.width as usize) * (self.height as usize) * 4;
            // SAFETY: `self.bits` points to `width * height * 4` writable bytes for the DIB lifetime.
            unsafe { std::slice::from_raw_parts_mut(self.bits, len) }
        }
    }

    impl Drop for DibSurface {
        fn drop(&mut self) {
            // SAFETY: Restores previous GDI object and frees DIB + memory DC cleanly.
            unsafe {
                let _ = SelectObject(self.hdc, self.old_obj);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.hdc);
            }
        }
    }

    #[derive(Debug, Default)]
    struct DemoScript {
        active: bool,
        elapsed: f32,
        stage: u8,
    }

    impl DemoScript {
        fn start(&mut self) {
            self.active = true;
            self.elapsed = 0.0;
            self.stage = 0;
        }

        fn cancel(&mut self) {
            self.active = false;
            self.elapsed = 0.0;
            self.stage = 0;
        }

        fn step(&mut self, dt: f32, animator: &mut NotchAnimator) {
            if !self.active {
                return;
            }
            self.elapsed += dt;

            // ~4.2 s Apple Dynamic Island showcase:
            // Listening (0:00 -> 0:02) -> Locked (0:02 -> 0:03) -> Thinking -> Done -> Collapse.
            if self.elapsed < 1.95 {
                if self.stage == 0 {
                    self.stage = 1;
                    animator.set_state(NotchVisualState::Listening { locked: false });
                }
                let phrase = (self.elapsed * 4.8).sin().abs() * 0.60
                    + (self.elapsed * 11.7).sin().abs() * 0.28
                    + 0.12;
                animator.push_rms(phrase * 0.72);
            } else if self.elapsed < 2.85 {
                if self.stage < 2 {
                    self.stage = 2;
                    animator.set_state(NotchVisualState::Listening { locked: true });
                }
                let soft = (self.elapsed * 5.4).sin().abs() * 0.50 + 0.14;
                animator.push_rms(soft * 0.62);
            } else if self.elapsed < 3.60 {
                if self.stage < 3 {
                    self.stage = 3;
                    animator.set_state(NotchVisualState::Thinking);
                }
            } else {
                if self.stage < 4 {
                    self.stage = 4;
                    animator.set_state(NotchVisualState::Done);
                }
                // Hand off to `NotchAnimator`'s built-in 0.70 s Done auto-dismiss -> critically-damped collapse.
                self.active = false;
            }
        }
    }

    struct OverlayWindowState {
        shared: Arc<SharedOverlayQueue>,
        animator: NotchAnimator,
        style: OverlayStyle,
        monitor: MonitorBounds,
        visible: bool,
        timer_running: bool,
        last_tick: Instant,
        dib: Option<DibSurface>,
        demo: DemoScript,
    }

    impl OverlayWindowState {
        fn new(shared: Arc<SharedOverlayQueue>, style: OverlayStyle) -> Self {
            let reduced = query_windows_reduced_motion();
            Self {
                shared,
                animator: NotchAnimator::new(reduced),
                style,
                monitor: query_active_monitor_bounds(),
                visible: false,
                timer_running: false,
                last_tick: Instant::now(),
                dib: None,
                demo: DemoScript::default(),
            }
        }

        fn drain_commands(&mut self, hwnd: HWND) {
            let mut batch = Vec::new();
            if let Ok(mut queue) = self.shared.commands.lock() {
                while let Some(cmd) = queue.pop_front() {
                    batch.push(cmd);
                }
            }

            let mut need_render = false;
            for cmd in batch {
                match cmd {
                    OverlayCommand::SetState { state, label } => {
                        self.demo.cancel();
                        if state != NotchVisualState::Hidden {
                            self.refresh_environment();
                        }
                        self.animator.set_state_with_label(state, label);
                        need_render = true;
                    }
                    OverlayCommand::SetStyle(new_style) => {
                        self.style = new_style;
                        if self.visible {
                            self.monitor = query_active_monitor_bounds();
                            need_render = true;
                        }
                    }
                    OverlayCommand::PreviewDemo => {
                        self.refresh_environment();
                        self.demo.start();
                        self.demo.step(0.016, &mut self.animator);
                        need_render = true;
                    }
                    OverlayCommand::Shutdown => {
                        self.stop_idle_resources(hwnd);
                        // SAFETY: Requests clean window teardown on this thread.
                        let _ = unsafe { DestroyWindow(hwnd) };
                        return;
                    }
                }
            }

            if need_render {
                self.last_tick = Instant::now();
                self.render_and_sync_timer(hwnd);
            }
        }

        fn on_timer(&mut self, hwnd: HWND) {
            let now = Instant::now();
            let dt = now
                .saturating_duration_since(self.last_tick)
                .as_secs_f32()
                .clamp(1.0 / 240.0, 0.05);
            self.last_tick = now;

            let rms = self.shared.take_rms();
            if rms > 0.0 {
                self.animator.push_rms(rms);
            }

            self.demo.step(dt, &mut self.animator);
            self.animator.step(dt);
            self.render_and_sync_timer(hwnd);
        }

        fn refresh_environment(&mut self) {
            self.monitor = query_active_monitor_bounds();
            self.animator
                .set_reduced_motion(query_windows_reduced_motion());
        }

        fn render_and_sync_timer(&mut self, hwnd: HWND) {
            let active = self.animator.is_animating() || self.demo.active;
            if !active {
                self.stop_idle_resources(hwnd);
                return;
            }

            let snapshot = self.animator.snapshot();
            let rect = compute_overlay_rect(self.monitor, self.style, &snapshot);
            let pixmap = render_notch_frame(&snapshot, self.style, rect.scale());

            let needs_new_dib = self
                .dib
                .as_ref()
                .is_none_or(|d| d.width != pixmap.width() || d.height != pixmap.height());
            if needs_new_dib {
                self.dib = DibSurface::new(pixmap.width(), pixmap.height());
            }

            if let Some(dib) = self.dib.as_mut() {
                rgba_premultiplied_to_bgra(pixmap.data(), dib.slice_mut());

                let dst_pt = POINT {
                    x: rect.x,
                    y: rect.y,
                };
                let size = SIZE {
                    cx: rect.width as i32,
                    cy: rect.height as i32,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };

                // SAFETY: `dib.hdc` contains a valid 32-bit premultiplied BGRA top-down DIB.
                let _ = unsafe {
                    UpdateLayeredWindow(
                        hwnd,
                        None,
                        Some(&dst_pt),
                        Some(&size),
                        Some(dib.hdc),
                        Some(&src_pt),
                        COLORREF(0),
                        Some(&blend),
                        ULW_ALPHA,
                    )
                };
            }

            if !self.visible {
                // SAFETY: `SW_SHOWNOACTIVATE` displays the topmost layered window without
                // stealing keyboard focus from the user's active application.
                let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                self.visible = true;
            }

            if !self.timer_running {
                // SAFETY: Starts the 60 fps animation timer ONLY while visible/animating.
                let id =
                    unsafe { SetTimer(Some(hwnd), ANIMATION_TIMER_ID, FRAME_INTERVAL_MS, None) };
                if id != 0 {
                    self.timer_running = true;
                }
            }
        }

        fn stop_idle_resources(&mut self, hwnd: HWND) {
            if self.timer_running {
                // SAFETY: Stops the animation timer so idle CPU drops to 0.00%.
                let _ = unsafe { KillTimer(Some(hwnd), ANIMATION_TIMER_ID) };
                self.timer_running = false;
            }
            if self.visible {
                // SAFETY: Hides the layered window without affecting focus.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                self.visible = false;
            }
            // Drop DIB surface so idle memory stays minimal.
            self.dib = None;
        }
    }

    fn query_windows_reduced_motion() -> bool {
        let mut client_area_animations = BOOL(1);
        // SAFETY: Queries Windows `SPI_GETCLIENTAREAANIMATION` accessibility preference.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut client_area_animations as *mut BOOL).cast::<c_void>()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && !client_area_animations.as_bool()
    }

    fn query_active_monitor_bounds() -> MonitorBounds {
        // SAFETY: Queries monitor containing the foreground window, falling back to cursor monitor.
        let fg = unsafe { GetForegroundWindow() };
        let hmonitor: HMONITOR = if !fg.0.is_null() {
            unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) }
        } else {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
        };

        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let has_info =
            !hmonitor.0.is_null() && unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool();

        let (full_rect, work_rect) = if has_info {
            (
                ScreenRect::new(
                    info.rcMonitor.left,
                    info.rcMonitor.top,
                    info.rcMonitor.right,
                    info.rcMonitor.bottom,
                ),
                ScreenRect::new(
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                ),
            )
        } else {
            (
                ScreenRect::new(0, 0, 1920, 1080),
                ScreenRect::new(0, 0, 1920, 1040),
            )
        };

        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        if !hmonitor.0.is_null() {
            // SAFETY: Queries Per-Monitor V2 effective DPI for `hmonitor`.
            if unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
                .is_err()
            {
                dpi_x = 96;
            }
        }

        MonitorBounds {
            full_rect,
            work_rect,
            dpi: if dpi_x == 0 { 96 } else { dpi_x },
        }
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        match msg {
            // Strictly prevent mouse clicks from activating or stealing focus.
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
            _ => {}
        }

        // SAFETY: `GWLP_USERDATA` holds a `*mut OverlayWindowState` valid until `WM_DESTROY`.
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut OverlayWindowState;
        if !ptr.is_null() {
            let state = unsafe { &mut *ptr };
            match msg {
                WM_APP_COMMAND => {
                    state.drain_commands(hwnd);
                    return LRESULT(0);
                }
                WM_TIMER if w_param.0 == ANIMATION_TIMER_ID => {
                    state.on_timer(hwnd);
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    state.stop_idle_resources(hwnd);
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    state.stop_idle_resources(hwnd);
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        PostQuitMessage(0);
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        } else if msg == WM_CLOSE {
            let _ = unsafe { DestroyWindow(hwnd) };
            return LRESULT(0);
        } else if msg == WM_DESTROY {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }

        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    pub(super) struct WinOverlayInner {
        shared: Arc<SharedOverlayQueue>,
        join_handle: Option<JoinHandle<()>>,
    }

    impl WinOverlayInner {
        pub(super) fn start(
            initial_style: OverlayStyle,
        ) -> Result<(Self, NotchOverlayHandle), YapError> {
            let shared = Arc::new(SharedOverlayQueue::new());
            let shared_for_thread = Arc::clone(&shared);
            let (ready_tx, ready_rx) = sync_channel::<Result<isize, String>>(1);

            let join_handle = thread::Builder::new()
                .name("yap-notch-overlay".into())
                .spawn(move || {
                    // Ensure Per-Monitor V2 DPI awareness BEFORE creating the HWND or querying DPI
                    // so Windows 11 never DWM-stretches or blurs the layered overlay bitmap.
                    enable_process_per_monitor_v2();
                    let _ = unsafe {
                        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                    };

                    let id = OVERLAY_CLASS_COUNTER.fetch_add(1, Ordering::Relaxed);
                    let class_name: Vec<u16> = format!("YapNotchOverlayClass_{id}")
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();

                    // SAFETY: Retrieves module handle for current process.
                    let hmodule = match unsafe { GetModuleHandleW(None) } {
                        Ok(m) => m,
                        Err(err) => {
                            let _ = ready_tx.send(Err(format!(
                                "GetModuleHandleW failed (HRESULT 0x{:08X})",
                                err.code().0 as u32
                            )));
                            return;
                        }
                    };
                    let hinstance = HINSTANCE(hmodule.0);

                    let wnd_class = WNDCLASSW {
                        lpfnWndProc: Some(overlay_wnd_proc),
                        hInstance: hinstance,
                        lpszClassName: PCWSTR(class_name.as_ptr()),
                        ..Default::default()
                    };

                    // SAFETY: Registers a unique window class for this overlay instance.
                    if unsafe { RegisterClassW(&wnd_class) } == 0 {
                        let _ =
                            ready_tx.send(Err("RegisterClassW failed for notch overlay".into()));
                        return;
                    }

                    let ex_style = WS_EX_NOACTIVATE
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST
                        | WS_EX_LAYERED
                        | WS_EX_TRANSPARENT;

                    // SAFETY: Creates one reusable hidden topmost layered click-through window
                    // that can NEVER activate or steal keyboard focus.
                    let hwnd = match unsafe {
                        CreateWindowExW(
                            ex_style,
                            PCWSTR(class_name.as_ptr()),
                            PCWSTR::null(),
                            WS_POPUP,
                            0,
                            0,
                            1,
                            1,
                            None,
                            None,
                            Some(hinstance),
                            None,
                        )
                    } {
                        Ok(h) => h,
                        Err(err) => {
                            let _ = unsafe {
                                UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance))
                            };
                            let _ = ready_tx.send(Err(format!(
                                "CreateWindowExW failed for notch overlay (HRESULT 0x{:08X})",
                                err.code().0 as u32
                            )));
                            return;
                        }
                    };

                    let mut state = Box::new(OverlayWindowState::new(
                        Arc::clone(&shared_for_thread),
                        initial_style,
                    ));
                    // SAFETY: Stores `state` pointer for the lifetime of the message loop;
                    // cleared in `WM_DESTROY` before `state` drops at the end of this function.
                    unsafe {
                        SetWindowLongPtrW(
                            hwnd,
                            GWLP_USERDATA,
                            (&mut *state as *mut OverlayWindowState) as isize,
                        );
                    }

                    let hwnd_raw = hwnd.0 as isize;
                    shared_for_thread
                        .hwnd_raw
                        .store(hwnd_raw, Ordering::Release);
                    let _ = ready_tx.send(Ok(hwnd_raw));

                    let mut msg = MSG::default();
                    // SAFETY: Event-driven Win32 message loop; sleeps at 0.00% CPU when hidden.
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }

                    shared_for_thread.hwnd_raw.store(0, Ordering::Release);
                    drop(state);
                    // SAFETY: Window is destroyed; unregister our unique class name cleanly.
                    let _ =
                        unsafe { UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance)) };
                })
                .map_err(|err| {
                    YapError::HookError(format!("failed to spawn notch overlay thread: {err}"))
                })?;

            match ready_rx.recv() {
                Ok(Ok(_hwnd_raw)) => {
                    let handle = NotchOverlayHandle {
                        shared: Arc::clone(&shared),
                    };
                    Ok((
                        Self {
                            shared,
                            join_handle: Some(join_handle),
                        },
                        handle,
                    ))
                }
                Ok(Err(msg)) => {
                    let _ = join_handle.join();
                    Err(YapError::HookError(msg))
                }
                Err(_) => {
                    let _ = join_handle.join();
                    Err(YapError::HookError(
                        "notch overlay thread exited before initialization completed".into(),
                    ))
                }
            }
        }
    }

    impl Drop for WinOverlayInner {
        fn drop(&mut self) {
            self.shared.push_command(OverlayCommand::Shutdown);
            let hwnd_raw = self.shared.hwnd_raw.load(Ordering::Acquire);
            if hwnd_raw != 0 {
                let hwnd = HWND(hwnd_raw as *mut c_void);
                // SAFETY: Ensures teardown even if command queue was already drained.
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Owns the dedicated native Win32 layered overlay thread (`"yap-notch-overlay"`).
///
/// Destroys the layered window, kills any active timer, and joins the thread cleanly on `Drop`.
pub struct NotchOverlay {
    #[cfg(windows)]
    _inner: win_impl::WinOverlayInner,
    #[cfg(not(windows))]
    _private: (),
}

impl NotchOverlay {
    /// Starts the overlay thread with `OverlayStyle::DynamicNotch`.
    pub fn start_default() -> Result<(Self, NotchOverlayHandle), YapError> {
        Self::start(OverlayStyle::DynamicNotch)
    }

    /// Starts the native Win32 layered overlay thread with the given initial style.
    pub fn start(initial_style: OverlayStyle) -> Result<(Self, NotchOverlayHandle), YapError> {
        #[cfg(windows)]
        {
            let (inner, handle) = win_impl::WinOverlayInner::start(initial_style)?;
            Ok((Self { _inner: inner }, handle))
        }
        #[cfg(not(windows))]
        {
            let _ = initial_style;
            Err(YapError::Unsupported(
                "Native Win32 layered overlay is only available on Windows".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yap_core::notch::{
        compute_overlay_rect, MonitorBounds, NotchAnimator, NotchVisualState, ScreenRect,
    };

    fn count_visible_pixels(pixmap: &Pixmap) -> usize {
        pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count()
    }

    fn count_pure_obsidian_pixels(pixmap: &Pixmap) -> usize {
        pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] == 0 && px[1] == 0 && px[2] == 0 && px[3] == 255)
            .count()
    }

    #[test]
    fn renders_pure_obsidian_core_and_all_five_states_at_1x_and_1_5x_dpi() {
        let monitor_100 = MonitorBounds {
            full_rect: ScreenRect::new(0, 0, 1920, 1080),
            work_rect: ScreenRect::new(0, 0, 1920, 1040),
            dpi: 96,
        };
        let monitor_150 = MonitorBounds {
            dpi: 144,
            ..monitor_100
        };

        let cases = [
            (NotchVisualState::Listening { locked: false }, None),
            (NotchVisualState::Listening { locked: true }, None),
            (NotchVisualState::Thinking, None),
            (NotchVisualState::Done, Some("Copied")),
            (NotchVisualState::Error, Some("Blocked")),
        ];

        for (state, label) in cases {
            let mut anim = NotchAnimator::new(true);
            anim.set_state_with_label(state, label);
            if matches!(state, NotchVisualState::Listening { .. }) {
                anim.push_rms(0.65);
                anim.step(4.2);
            } else {
                anim.step(0.1);
            }
            let snap = anim.snapshot();

            for (monitor, style) in [
                (monitor_100, OverlayStyle::DynamicNotch),
                (monitor_150, OverlayStyle::DynamicNotch),
                (monitor_100, OverlayStyle::BottomPill),
            ] {
                let rect = compute_overlay_rect(monitor, style, &snap);
                let pixmap = render_notch_frame(&snap, style, rect.scale());
                assert_eq!(pixmap.width(), rect.width, "{state:?} width mismatch");
                assert_eq!(pixmap.height(), rect.height, "{state:?} height mismatch");

                let visible = count_visible_pixels(&pixmap);
                assert!(
                    visible > 800,
                    "{state:?} at scale {} produced too few visible pixels ({visible})",
                    rect.scale()
                );

                let obsidian = count_pure_obsidian_pixels(&pixmap);
                assert!(
                    obsidian > 500,
                    "{state:?} must render a 100% opaque #000000 obsidian core (got {obsidian} px)"
                );

                // Outer shadow padding corner must remain transparent.
                let corner = &pixmap.data()[0..4];
                assert_eq!(corner[3], 0, "{state:?} corner pixel must stay transparent");
            }
        }
    }

    #[test]
    fn enable_per_monitor_dpi_awareness_is_safe_and_idempotent() {
        enable_per_monitor_dpi_awareness();
        enable_per_monitor_dpi_awareness();
    }

    #[test]
    fn rasterizes_crisp_native_text_and_fixed_width_tabular_timer_digits() {
        let mask = rasterize_text_mask("Thinking", 13.5).expect("should rasterize native text");
        assert!(mask.width > 20 && mask.height > 8);
        let lit_pixels = mask.coverage.iter().filter(|&&c| c > 32).count();
        assert!(
            lit_pixels > 25,
            "expected crisp non-empty text coverage, got {lit_pixels}"
        );
        let peak_alpha = mask.coverage.iter().copied().max().unwrap_or(0);
        assert!(
            peak_alpha > 200,
            "2x supersampled text should produce crisp high-contrast strokes (peak={peak_alpha})"
        );

        // Tabular numeral invariant (.monospacedDigit()): all M:SS timers have identical width!
        let w_00 = measure_tabular_timer_width("0:00", 13.5);
        let w_01 = measure_tabular_timer_width("0:01", 13.5);
        let w_04 = measure_tabular_timer_width("0:04", 13.5);
        let w_88 = measure_tabular_timer_width("8:88", 13.5);
        assert!(w_00 > 18.0);
        assert_eq!(w_00, w_01);
        assert_eq!(w_00, w_04);
        assert_eq!(w_00, w_88);
    }

    #[test]
    fn hidden_state_renders_fully_transparent_pixmap() {
        let anim = NotchAnimator::new(true);
        let snap = anim.snapshot();
        let pixmap = render_notch_frame(&snap, OverlayStyle::DynamicNotch, 1.0);
        assert_eq!(count_visible_pixels(&pixmap), 0);
    }

    #[test]
    fn converts_premultiplied_rgba_to_bgra_accurately() {
        let rgba = [10u8, 20, 30, 200, 100, 150, 250, 255];
        let mut bgra = [0u8; 8];
        rgba_premultiplied_to_bgra(&rgba, &mut bgra);
        assert_eq!(bgra, [30, 20, 10, 200, 250, 150, 100, 255]);
    }

    #[test]
    fn overlay_lifecycle_transitions_and_drops_cleanly() {
        let (overlay, handle) =
            NotchOverlay::start(OverlayStyle::DynamicNotch).expect("overlay should start cleanly");
        handle.show_listening(false);
        handle.push_rms(0.55);
        std::thread::sleep(std::time::Duration::from_millis(25));
        handle.show_listening(true);
        handle.show_thinking();
        handle.show_done_with_label("Copied");
        handle.show_error_with_label("Blocked");
        handle.set_style(OverlayStyle::BottomPill);
        handle.hide();
        std::thread::sleep(std::time::Duration::from_millis(25));
        drop(overlay);
    }

    #[test]
    fn preview_demo_starts_and_drops_cleanly() {
        let (overlay, handle) =
            NotchOverlay::start_default().expect("default overlay should start cleanly");
        handle.preview_demo();
        std::thread::sleep(std::time::Duration::from_millis(40));
        drop(overlay);
    }
}
