//! Native macOS non-activating `NSPanel` Apple Dynamic Island (and Bottom Pill) overlay.
//!
//! Architecture & hard-target invariants:
//! - Strictly ZERO `WKWebView` (`tiny-skia` + `CoreText` SF Pro masks -> `CGImageRef` on `NSPanel`).
//! - Strictly ZERO focus stealing (`NSWindowStyleMaskNonactivatingPanel`, `ignoresMouseEvents = YES`).
//! - Strictly `0%` idle CPU: the render thread parks on a `Condvar` whenever hidden and wakes
//!   only on state changes.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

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

/// Grayscale anti-aliased coverage mask produced by native macOS `CoreText` SF Pro rendering.
#[derive(Debug, Clone)]
pub struct TextMask {
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

/// No-op on macOS (CoreGraphics handles Retina backing scale factors automatically).
pub fn enable_per_monitor_dpi_awareness() {}

/// Rasterizes a UTF-8 string into an 8-bit grayscale coverage mask using macOS `CoreText` SF Pro.
#[must_use]
pub fn rasterize_text_mask(text: &str, font_px: f32) -> Option<TextMask> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, CString};
        extern "C" {
            fn yap_mac_rasterize_text_mask(
                text_utf8: *const c_char,
                font_px: f32,
                out_w: *mut u32,
                out_h: *mut u32,
                out_buf: *mut *mut u8,
            ) -> bool;
            fn yap_mac_free_zeroed(ptr: *mut u8, len: usize);
        }
        let c_text = CString::new(text).ok()?;
        let mut w: u32 = 0;
        let mut h: u32 = 0;
        let mut buf_ptr: *mut u8 = std::ptr::null_mut();
        // SAFETY: Valid C string and stack out pointers matching C ABI.
        let ok = unsafe {
            yap_mac_rasterize_text_mask(c_text.as_ptr(), font_px, &mut w, &mut h, &mut buf_ptr)
        };
        if !ok || buf_ptr.is_null() || w == 0 || h == 0 {
            return None;
        }
        let total = (w as usize).saturating_mul(h as usize);
        let coverage = unsafe { std::slice::from_raw_parts(buf_ptr, total) }.to_vec();
        unsafe { yap_mac_free_zeroed(buf_ptr, total) };
        Some(TextMask {
            width: w,
            height: h,
            coverage,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (text, font_px);
        None
    }
}

fn clamp_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.5, 5.0)
    } else {
        2.0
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

fn composite_text_mask(
    pixmap: &mut Pixmap,
    mask: &TextMask,
    dst_x: i32,
    dst_y: i32,
    color: Rgba8,
    opacity: f32,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.data_mut();
    let sr = f32::from(color.r) / 255.0;
    let sg = f32::from(color.g) / 255.0;
    let sb = f32::from(color.b) / 255.0;
    let sa_base = (f32::from(color.a) / 255.0) * opacity.clamp(0.0, 1.0);

    for my in 0..mask.height as i32 {
        let py = dst_y + my;
        if py < 0 || py >= ph {
            continue;
        }
        for mx in 0..mask.width as i32 {
            let px = dst_x + mx;
            if px < 0 || px >= pw {
                continue;
            }
            let cov = mask.coverage[(my as u32 * mask.width + mx as u32) as usize];
            if cov == 0 {
                continue;
            }
            let sa = sa_base * (f32::from(cov) / 255.0);
            let idx = ((py as u32 * pw as u32 + px as u32) * 4) as usize;
            let dr = f32::from(pixels[idx]) / 255.0;
            let dg = f32::from(pixels[idx + 1]) / 255.0;
            let db = f32::from(pixels[idx + 2]) / 255.0;
            let da = f32::from(pixels[idx + 3]) / 255.0;
            let inv = 1.0 - sa;
            pixels[idx] = ((sr * sa + dr * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 1] = ((sg * sa + dg * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 2] = ((sb * sa + db * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 3] = ((sa + da * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

/// Renders a single anti-aliased premultiplied-RGBA frame of Yap's Apple Dynamic Island /
/// Bottom Pill using `tiny-skia` + native `CoreText` SF Pro masks at Retina `scale`.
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

    let shadow_bias = match style {
        OverlayStyle::DynamicNotch => 1.0,
        OverlayStyle::BottomPill => 0.80,
    };
    for (spread, dy, alpha) in [
        (7.0, 4.0 * shadow_bias, 0.045),
        (4.5, 2.8 * shadow_bias, 0.090),
        (2.5, 1.8 * shadow_bias, 0.145),
        (1.0, 0.9 * shadow_bias, 0.210),
    ] {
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

    let inset = snapshot.render_state.concentric_inset() * s;
    let badge_r = concentric_inner_radius(outer_r, inset).max(5.5 * s);
    let badge_cx = left + inset + badge_r;
    let content_alpha = ((cw / (88.0 * s)) - 0.35).clamp(0.0, 1.0) * opacity;
    if content_alpha <= 0.01 {
        return pixmap;
    }

    match snapshot.render_state {
        NotchVisualState::Listening { locked } => {
            let accent = if locked {
                NotchPalette::APPLE_ORANGE
            } else {
                NotchPalette::APPLE_RED
            };
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy,
                badge_r,
                color_from_rgba8(accent, 0.20 * content_alpha),
            );
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy,
                (badge_r * 0.36).max(3.5 * s),
                color_from_rgba8(accent, content_alpha),
            );

            let right_edge = left + cw - inset - 5.0 * s;
            let timer = format_elapsed_timer(snapshot.elapsed_secs);
            let mut trailing_left = right_edge;
            if let Some(mask) = rasterize_text_mask(&timer, 13.5 * s) {
                trailing_left = right_edge - mask.width as f32;
                let tx = trailing_left.round() as i32;
                let ty = (cy - mask.height as f32 * 0.5).round() as i32;
                composite_text_mask(
                    &mut pixmap,
                    &mask,
                    tx,
                    ty,
                    NotchPalette::TEXT_PRIMARY,
                    content_alpha,
                );
            }

            let wave_left = badge_cx + badge_r + 12.0 * s;
            let wave_right = (trailing_left - 10.0 * s).max(wave_left + 20.0 * s);
            let zone_w = wave_right - wave_left;
            let desired_w = (76.0 * s).min(zone_w);
            let start_x = wave_left + (zone_w - desired_w) * 0.5;
            let slot = desired_w / (WAVEFORM_BAR_COUNT as f32);
            let bar_w = (slot * 0.44).clamp(3.0 * s, 4.4 * s).round().max(2.0);
            let min_h = (4.6 * s).round().max(4.0);
            let max_h = (ch * 0.58).round().max(min_h + 4.0);

            for (idx, &raw_level) in snapshot.bars.iter().enumerate() {
                let level = raw_level.clamp(0.0, 1.0);
                let bh = (min_h + (max_h - min_h) * level).round();
                let bx = (start_x + (idx as f32 + 0.5) * slot - bar_w * 0.5).round();
                let by = (cy - bh * 0.5).round();
                let color = NotchPalette::waveform_bar_color(level);
                if let Some(bar_path) = build_rounded_rect(bx, by, bar_w, bh, bar_w * 0.5) {
                    let paint = solid_paint(color_from_rgba8(
                        color,
                        (0.86 + 0.14 * level) * content_alpha,
                    ));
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
        NotchVisualState::Thinking => {
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy,
                badge_r,
                color_from_rgba8(NotchPalette::BADGE_SURFACE, content_alpha),
            );
            let ring_r = (badge_r * 0.62).max(5.0 * s);
            let start_angle = snapshot.thinking_phase - PI * 0.5;
            let mut arc = PathBuilder::new();
            for step in 0..=24 {
                let angle = start_angle + 1.5 * PI * (step as f32 / 24.0);
                let x = badge_cx + ring_r * angle.cos();
                let y = cy + ring_r * angle.sin();
                if step == 0 {
                    arc.move_to(x, y);
                } else {
                    arc.line_to(x, y);
                }
            }
            if let Some(path) = arc.finish() {
                let paint = solid_paint(color_from_rgba8(NotchPalette::APPLE_BLUE, content_alpha));
                let stroke = Stroke {
                    width: 2.35 * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            draw_label(
                &mut pixmap,
                snapshot.effective_label(),
                badge_cx + badge_r,
                left + cw - inset,
                cy,
                13.5 * s,
                content_alpha,
            );
        }
        NotchVisualState::Done => {
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy,
                badge_r,
                color_from_rgba8(NotchPalette::APPLE_GREEN, content_alpha),
            );
            let mut check = PathBuilder::new();
            check.move_to(badge_cx - 5.1 * s, cy + 0.3 * s);
            check.line_to(badge_cx - 1.4 * s, cy + 4.1 * s);
            check.line_to(badge_cx + 5.5 * s, cy - 3.9 * s);
            if let Some(path) = check.finish() {
                let paint = solid_paint(color_from_rgba8(Rgba8::rgb(255, 255, 255), content_alpha));
                let stroke = Stroke {
                    width: 2.45 * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            draw_label(
                &mut pixmap,
                snapshot.effective_label(),
                badge_cx + badge_r,
                left + cw - inset,
                cy,
                13.5 * s,
                content_alpha,
            );
        }
        NotchVisualState::Error => {
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy,
                badge_r,
                color_from_rgba8(NotchPalette::APPLE_RED, content_alpha),
            );
            let mut bar = PathBuilder::new();
            bar.move_to(badge_cx, cy - 5.2 * s);
            bar.line_to(badge_cx, cy + 0.8 * s);
            if let Some(path) = bar.finish() {
                let paint = solid_paint(color_from_rgba8(Rgba8::rgb(255, 255, 255), content_alpha));
                let stroke = Stroke {
                    width: 2.5 * s,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
            fill_circle(
                &mut pixmap,
                badge_cx,
                cy + 4.7 * s,
                1.5 * s,
                color_from_rgba8(Rgba8::rgb(255, 255, 255), content_alpha),
            );
            draw_label(
                &mut pixmap,
                snapshot.effective_label(),
                badge_cx + badge_r,
                left + cw - inset,
                cy,
                13.5 * s,
                content_alpha,
            );
        }
        NotchVisualState::Hidden => {}
    }

    pixmap
}

fn draw_label(
    pixmap: &mut Pixmap,
    label: &str,
    zone_left: f32,
    zone_right: f32,
    center_y: f32,
    font_px: f32,
    opacity: f32,
) {
    if label.is_empty() {
        return;
    }
    if let Some(mask) = rasterize_text_mask(label, font_px) {
        let avail_w = (zone_right - zone_left).max(0.0);
        let dx = (zone_left + (avail_w - mask.width as f32) * 0.5 - 1.0).round() as i32;
        let dy = (center_y - mask.height as f32 * 0.5).round() as i32;
        composite_text_mask(pixmap, &mask, dx, dy, NotchPalette::TEXT_PRIMARY, opacity);
    }
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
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
    cvar: Condvar,
    pending_rms_bits: AtomicU32,
}

impl SharedOverlayQueue {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn new() -> Self {
        Self {
            commands: Mutex::new(VecDeque::with_capacity(16)),
            cvar: Condvar::new(),
            pending_rms_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }

    fn push_command(&self, cmd: OverlayCommand) {
        if let Ok(mut queue) = self.commands.lock() {
            if queue.len() >= 64 {
                queue.pop_front();
            }
            queue.push_back(cmd);
            self.cvar.notify_one();
        }
    }

    fn push_rms(&self, rms: f32) {
        if !rms.is_finite() || rms <= 0.0 {
            return;
        }
        let mut current = self.pending_rms_bits.load(Ordering::Relaxed);
        loop {
            let cur_val = f32::from_bits(current);
            if rms <= cur_val {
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

    #[cfg(target_os = "macos")]
    fn take_rms(&self) -> f32 {
        f32::from_bits(
            self.pending_rms_bits
                .swap(0.0f32.to_bits(), Ordering::AcqRel),
        )
    }
}

/// Thread-safe handle matching `yap-win::overlay::NotchOverlayHandle`.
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

    pub fn preview_demo(&self) {
        self.shared.push_command(OverlayCommand::PreviewDemo);
    }
}

/// Owned handle to Yap's native macOS Dynamic Island `NSPanel` overlay thread.
pub struct NotchOverlay {
    shared: Arc<SharedOverlayQueue>,
    #[cfg(target_os = "macos")]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for NotchOverlay {
    fn drop(&mut self) {
        self.shared.push_command(OverlayCommand::Shutdown);
        #[cfg(target_os = "macos")]
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl NotchOverlay {
    pub fn start_default() -> Result<(Self, NotchOverlayHandle), YapError> {
        Self::start(OverlayStyle::default())
    }

    pub fn start(initial_style: OverlayStyle) -> Result<(Self, NotchOverlayHandle), YapError> {
        #[cfg(target_os = "macos")]
        {
            use std::ffi::c_void;
            use std::time::{Duration, Instant};
            use yap_core::notch::NotchAnimator;

            extern "C" {
                fn yap_mac_overlay_create() -> *mut c_void;
                fn yap_mac_overlay_present(
                    handle: *mut c_void,
                    rgba_premul: *const u8,
                    px_w: u32,
                    px_h: u32,
                    scale: f32,
                    style_is_notch: bool,
                );
                fn yap_mac_overlay_hide(handle: *mut c_void);
                fn yap_mac_overlay_destroy(handle: *mut c_void);
            }

            let shared = Arc::new(SharedOverlayQueue::new());
            let shared_worker = Arc::clone(&shared);
            let thread = std::thread::Builder::new()
                .name("yap-mac-notch".into())
                .spawn(move || {
                    let panel = unsafe { yap_mac_overlay_create() };
                    if panel.is_null() {
                        return;
                    }
                    let mut animator = NotchAnimator::new(false);
                    let mut style = initial_style;
                    let mut demo_start: Option<Instant> = None;
                    let mut last_tick = Instant::now();
                    let mut visible = false;
                    let scale = 2.0f32;

                    loop {
                        let is_active = animator.is_animating() || demo_start.is_some();
                        let mut shutdown = false;

                        if let Ok(mut queue) = shared_worker.commands.lock() {
                            if !is_active && queue.is_empty() {
                                // Sleep completely at 0% CPU while hidden.
                                if let Ok(woken) = shared_worker.cvar.wait(queue) {
                                    queue = woken;
                                } else {
                                    break;
                                }
                            }
                            while let Some(cmd) = queue.pop_front() {
                                match cmd {
                                    OverlayCommand::SetState { state, label } => {
                                        demo_start = None;
                                        animator.set_state_with_label(state, label);
                                    }
                                    OverlayCommand::SetStyle(next_style) => {
                                        style = next_style;
                                    }
                                    OverlayCommand::PreviewDemo => {
                                        demo_start = Some(Instant::now());
                                        animator.set_state(NotchVisualState::Listening {
                                            locked: false,
                                        });
                                    }
                                    OverlayCommand::Shutdown => {
                                        shutdown = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if shutdown {
                            break;
                        }

                        if let Some(started) = demo_start {
                            let t = started.elapsed().as_secs_f32();
                            if t < 1.2 {
                                animator.push_rms(0.45 + 0.35 * (t * 7.0).sin().abs());
                            } else if t < 2.2 {
                                animator.set_state(NotchVisualState::Listening { locked: true });
                                animator.push_rms(0.35 + 0.45 * (t * 5.0).cos().abs());
                            } else if t < 3.2 {
                                animator.set_state(NotchVisualState::Thinking);
                            } else if t < 4.0 {
                                animator.set_state(NotchVisualState::Done);
                            } else {
                                animator.set_state(NotchVisualState::Hidden);
                                demo_start = None;
                            }
                        }

                        let rms = shared_worker.take_rms();
                        if rms > 0.0 {
                            animator.push_rms(rms);
                        }

                        let now = Instant::now();
                        let dt = now
                            .duration_since(last_tick)
                            .as_secs_f32()
                            .clamp(0.001, 0.05);
                        last_tick = now;
                        animator.step(dt);

                        let snap = animator.snapshot();
                        if snap.render_state == NotchVisualState::Hidden && snap.opacity <= 0.002 {
                            if visible {
                                unsafe { yap_mac_overlay_hide(panel) };
                                visible = false;
                            }
                        } else {
                            let pixmap = render_notch_frame(&snap, style, scale);
                            let data = pixmap.data();
                            unsafe {
                                yap_mac_overlay_present(
                                    panel,
                                    data.as_ptr(),
                                    pixmap.width(),
                                    pixmap.height(),
                                    scale,
                                    style == OverlayStyle::DynamicNotch,
                                );
                            }
                            visible = true;
                        }

                        std::thread::sleep(Duration::from_millis(16));
                    }

                    unsafe { yap_mac_overlay_destroy(panel) };
                })
                .map_err(|e| YapError::Unsupported(format!("Failed to start notch thread: {e}")))?;

            let handle = NotchOverlayHandle {
                shared: Arc::clone(&shared),
            };
            Ok((
                Self {
                    shared,
                    thread: Some(thread),
                },
                handle,
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = initial_style;
            Err(YapError::Unsupported(
                "macOS NSPanel overlay is only available on macOS".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yap_core::notch::NotchAnimator;

    #[test]
    fn renders_hidden_empty_and_listening_opaque_island() {
        let mut anim = NotchAnimator::new(true);
        let hidden_frame = render_notch_frame(&anim.snapshot(), OverlayStyle::DynamicNotch, 2.0);
        assert!(hidden_frame.data().iter().all(|&b| b == 0));

        anim.set_state(NotchVisualState::Listening { locked: false });
        for _ in 0..30 {
            anim.push_rms(0.6);
            anim.step(0.016);
        }
        let listening = render_notch_frame(&anim.snapshot(), OverlayStyle::DynamicNotch, 2.0);
        assert!(listening.data().iter().any(|&b| b != 0));
    }
}
