//! Pure-Rust Apple Dynamic Island spring physics, concentric geometry, 7-bar waveform smoothing,
//! tabular timer formatting, obsidian palette tokens, and Per-Monitor V2 DPI layout math.
//!
//! Zero Win32 or rendering dependencies — tested deterministically via `cargo test -p yap-core`.

use std::f32::consts::TAU;

use crate::config::OverlayStyle;

/// Bold, clean, symmetrical 7-bar Apple Voice Memos style waveform count.
pub const WAVEFORM_BAR_COUNT: usize = 7;

/// Concentric leading badge target diameter (pt/logical px) for standard 40px island.
pub const LEADING_BADGE_DIAMETER_LOGICAL: f32 = 28.0;

/// Concentric outer-to-inner inset (pt/logical px) for standard 40px island (`20 - 6 = 14 => 28px`).
pub const CAPSULE_INSET_LOGICAL: f32 = 6.0;

/// Hugs the top screen bezel with zero awkward forehead gap in `DynamicNotch` mode.
pub const TOP_MARGIN_LOGICAL: f32 = 6.0;

/// Distance above `work_rect.bottom` (above taskbar) in `BottomPill` mode.
pub const BOTTOM_PILL_MARGIN_LOGICAL: f32 = 24.0;

/// How long the `Done` confirmation state remains visible before auto-dismissing.
pub const DONE_AUTO_DISMISS_SECS: f32 = 0.70;

/// How long the `Error` state remains visible before auto-dismissing.
pub const ERROR_AUTO_DISMISS_SECS: f32 = 1.80;

/// Logical padding around the capsule for soft drop shadow, specular rim, and error shake.
pub const OVERLAY_SHADOW_PADDING_LOGICAL: f32 = 22.0;

/// Maximum logical capsule width (covers 252px locked Listening + elastic overshoot + shake).
pub const OVERLAY_MAX_CAPSULE_WIDTH_LOGICAL: f32 = 276.0;

/// Maximum logical capsule height (covers 44px locked Listening + elastic overshoot).
pub const OVERLAY_MAX_CAPSULE_HEIGHT_LOGICAL: f32 = 52.0;

/// Elastic expand spring tuning (~4% organic Apple Dynamic Island bounce).
pub const EXPAND_SPRING_STIFFNESS: f32 = 340.0;
pub const EXPAND_SPRING_DAMPING: f32 = 26.0;

/// Critically-damped collapse spring tuning (crisp exit without bounce).
pub const COLLAPSE_SPRING_STIFFNESS: f32 = 380.0;
pub const COLLAPSE_SPRING_DAMPING: f32 = 36.0;

const HIDDEN_TUCK_OFFSET_LOGICAL: f32 = -14.0;
const MAX_SPRING_SUBSTEP_SECS: f32 = 1.0 / 120.0;

const BAR_ENVELOPE: [f32; WAVEFORM_BAR_COUNT] = [0.44, 0.68, 0.88, 1.00, 0.88, 0.68, 0.44];

/// Straight (non-premultiplied) 8-bit RGBA color token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[must_use]
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let blend = |x: u8, y: u8| -> u8 {
            (f32::from(x) + (f32::from(y) - f32::from(x)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            r: blend(a.r, b.r),
            g: blend(a.g, b.g),
            b: blend(a.b, b.b),
            a: blend(a.a, b.a),
        }
    }
}

/// Authentic Apple Dynamic Island obsidian & system accent color tokens.
pub struct NotchPalette;

impl NotchPalette {
    /// Pure obsidian black hardware cutout core (`#000000`, 100% opaque).
    pub const ISLAND_BG: Rgba8 = Rgba8::rgba(0, 0, 0, 255);
    /// Whisper-thin top specular hardware rim (`rgba(255, 255, 255, 0.11)`).
    pub const ISLAND_BORDER_TOP: Rgba8 = Rgba8::rgba(255, 255, 255, 28);
    /// Whisper-thin bottom specular rim (`rgba(255, 255, 255, 0.04)`).
    pub const ISLAND_BORDER_BOTTOM: Rgba8 = Rgba8::rgba(255, 255, 255, 10);
    /// Apple dark elevated badge circle (`#1C1C1E`).
    pub const BADGE_SURFACE: Rgba8 = Rgba8::rgba(28, 28, 30, 255);
    /// High-contrast pure white primary text on `#000000`.
    pub const TEXT_PRIMARY: Rgba8 = Rgba8::rgba(255, 255, 255, 245);
    /// Apple secondary gray (`#AEAEB2`).
    pub const TEXT_SECONDARY: Rgba8 = Rgba8::rgba(174, 174, 178, 255);
    /// Apple System Red (`#FF453A` — live mic indicator / error badge).
    pub const APPLE_RED: Rgba8 = Rgba8::rgba(255, 69, 58, 255);
    /// Apple System Orange (`#FF9F0A` — warm waveform / locked accent).
    pub const APPLE_ORANGE: Rgba8 = Rgba8::rgba(255, 159, 10, 255);
    /// Apple System Blue (`#0A84FF` — thinking spinner arc).
    pub const APPLE_BLUE: Rgba8 = Rgba8::rgba(10, 132, 255, 255);
    /// Apple System Green (`#30D158` — done checkmark badge).
    pub const APPLE_GREEN: Rgba8 = Rgba8::rgba(48, 209, 88, 255);
    /// Crisp Voice Memos white bar base.
    pub const WAVEFORM_BAR_TOP: Rgba8 = Self::TEXT_PRIMARY;
    /// Warm amber-coral accent for energetic speech bars.
    pub const WAVEFORM_BAR_BOTTOM: Rgba8 = Self::APPLE_ORANGE;

    /// High-contrast Apple Voice Memos bar color ramp on `#000000`:
    /// crisp white on soft/normal speech, warming to `#FF9F0A` and `#FF453A` on loud peaks.
    #[must_use]
    pub fn waveform_bar_color(level: f32) -> Rgba8 {
        let clamped = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if clamped <= 0.55 {
            Self::WAVEFORM_BAR_TOP
        } else if clamped <= 0.82 {
            let t = (clamped - 0.55) / (0.82 - 0.55);
            Rgba8::lerp(Self::WAVEFORM_BAR_TOP, Self::APPLE_ORANGE, t)
        } else {
            let t = (clamped - 0.82) / (1.0 - 0.82);
            Rgba8::lerp(Self::APPLE_ORANGE, Self::APPLE_RED, t)
        }
    }
}

/// Computes the exact mathematically concentric inner corner radius (`max(outer_radius - inset, 0)`).
#[must_use]
pub fn concentric_inner_radius(outer_radius: f32, inset: f32) -> f32 {
    if !outer_radius.is_finite() || !inset.is_finite() {
        return 0.0;
    }
    (outer_radius - inset).max(0.0)
}

/// Formats elapsed recording seconds as fixed-width tabular `"M:SS"` (`"0:00"`, `"0:09"`, `"1:23"`).
#[must_use]
pub fn format_elapsed_timer(elapsed_secs: f32) -> String {
    let total_secs = if elapsed_secs.is_finite() && elapsed_secs > 0.0 {
        elapsed_secs.floor().min(5999.0) as u32
    } else {
        0
    };
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

/// Visual state of the Dynamic Island / Bottom Pill overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotchVisualState {
    #[default]
    Hidden,
    Listening {
        locked: bool,
    },
    Thinking,
    Done,
    Error,
}

impl NotchVisualState {
    /// Target logical `(width_px, height_px, opacity, offset_y_px)` for this state.
    #[must_use]
    pub const fn targets(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Hidden => (84.0, 12.0, 0.0, HIDDEN_TUCK_OFFSET_LOGICAL),
            Self::Listening { locked: false } => (228.0, 40.0, 1.0, 0.0),
            Self::Listening { locked: true } => (252.0, 44.0, 1.0, 0.0),
            Self::Thinking => (154.0, 38.0, 1.0, 0.0),
            Self::Done => (136.0, 38.0, 1.0, 0.0),
            Self::Error => (158.0, 38.0, 1.0, 0.0),
        }
    }

    /// Concentric edge inset (logical px) for the leading badge in this state.
    #[must_use]
    pub const fn concentric_inset(self) -> f32 {
        match self {
            Self::Listening { locked: false } => CAPSULE_INSET_LOGICAL,
            Self::Listening { locked: true } => 7.0,
            Self::Thinking | Self::Done | Self::Error => 5.5,
            Self::Hidden => 3.0,
        }
    }

    /// Exact concentric leading circular badge radius (`outer_radius - concentric_inset`).
    #[must_use]
    pub fn leading_badge_radius(self) -> f32 {
        let (_, height, _, _) = self.targets();
        concentric_inner_radius(height * 0.5, self.concentric_inset())
    }

    /// Default compact status label for this state.
    #[must_use]
    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::Hidden | Self::Listening { locked: false } => "",
            Self::Listening { locked: true } => "Locked",
            Self::Thinking => "Thinking",
            Self::Done => "Done",
            Self::Error => "Error",
        }
    }
}

/// 1-D spring oscillator supporting elastic expand and critically-damped collapse tuning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringValue {
    pub position: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringValue {
    #[must_use]
    pub const fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            position: initial,
            velocity: 0.0,
            target: initial,
            stiffness,
            damping,
        }
    }

    pub fn set_tuning(&mut self, stiffness: f32, damping: f32) {
        if stiffness.is_finite() && stiffness > 0.0 {
            self.stiffness = stiffness;
        }
        if damping.is_finite() && damping > 0.0 {
            self.damping = damping;
        }
    }

    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    pub fn snap(&mut self, value: f32) {
        let safe = if value.is_finite() { value } else { 0.0 };
        self.position = safe;
        self.target = safe;
        self.velocity = 0.0;
    }

    pub fn impulse(&mut self, velocity_delta: f32) {
        if velocity_delta.is_finite() {
            self.velocity += velocity_delta;
        }
    }

    pub fn step(&mut self, dt_secs: f32) {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }
        let mut remaining = dt_secs.min(0.1);
        while remaining > 0.0 {
            let sub_dt = remaining.min(MAX_SPRING_SUBSTEP_SECS);
            let displacement = self.position - self.target;
            let accel = -self.stiffness * displacement - self.damping * self.velocity;
            self.velocity += accel * sub_dt;
            self.position += self.velocity * sub_dt;
            remaining -= sub_dt;
        }

        if (self.position - self.target).abs() <= 0.005 && self.velocity.abs() <= 0.05 {
            self.position = self.target;
            self.velocity = 0.0;
        }
    }

    #[must_use]
    pub fn is_settled(&self, eps: f32) -> bool {
        let tol = eps.max(1e-5);
        (self.position - self.target).abs() <= tol && self.velocity.abs() <= tol * 5.0
    }
}

/// Immutable per-frame state handed to the native `tiny-skia` + GDI renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotchFrameSnapshot {
    pub state: NotchVisualState,
    /// Last active non-hidden state (keeps icon/label intact while fading out to `Hidden`).
    pub render_state: NotchVisualState,
    /// Optional short status override (e.g. `Some("Copied")`, `Some("Blocked")`, `Some("No Mic")`).
    pub status_label: Option<&'static str>,
    pub width_px: f32,
    pub height_px: f32,
    pub opacity: f32,
    /// Signed tuck offset in logical px (`0.0` at rest, negative while sliding in/out).
    pub offset_y_px: f32,
    pub error_shake_x: f32,
    pub thinking_phase: f32,
    pub elapsed_secs: f32,
    pub bars: [f32; WAVEFORM_BAR_COUNT],
    pub reduced_motion: bool,
}

impl NotchFrameSnapshot {
    /// Resolves the short status label to display (explicit override or state's compact default).
    #[must_use]
    pub fn effective_label(&self) -> &'static str {
        self.status_label
            .unwrap_or_else(|| self.render_state.compact_label())
    }
}

/// Drives all Apple Dynamic Island spring animations, auto-dismiss timers, and 7-bar waveform smoothing.
#[derive(Debug, Clone)]
pub struct NotchAnimator {
    state: NotchVisualState,
    render_state: NotchVisualState,
    status_label: Option<&'static str>,
    reduced_motion: bool,
    width: SpringValue,
    height: SpringValue,
    opacity: SpringValue,
    offset_y: SpringValue,
    error_shake_x: SpringValue,
    bars: [f32; WAVEFORM_BAR_COUNT],
    target_rms: f32,
    thinking_phase: f32,
    elapsed_secs: f32,
    state_elapsed_secs: f32,
}

impl NotchAnimator {
    #[must_use]
    pub fn new(reduced_motion: bool) -> Self {
        let (w, h, o, y) = NotchVisualState::Hidden.targets();
        Self {
            state: NotchVisualState::Hidden,
            render_state: NotchVisualState::Hidden,
            status_label: None,
            reduced_motion,
            width: SpringValue::new(w, EXPAND_SPRING_STIFFNESS, EXPAND_SPRING_DAMPING),
            height: SpringValue::new(h, EXPAND_SPRING_STIFFNESS, EXPAND_SPRING_DAMPING),
            opacity: SpringValue::new(o, COLLAPSE_SPRING_STIFFNESS, COLLAPSE_SPRING_DAMPING),
            offset_y: SpringValue::new(y, EXPAND_SPRING_STIFFNESS, EXPAND_SPRING_DAMPING),
            error_shake_x: SpringValue::new(0.0, 680.0, 19.0),
            bars: [0.0; WAVEFORM_BAR_COUNT],
            target_rms: 0.0,
            thinking_phase: 0.0,
            elapsed_secs: 0.0,
            state_elapsed_secs: 0.0,
        }
    }

    #[must_use]
    pub const fn state(&self) -> NotchVisualState {
        self.state
    }

    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if reduced_motion {
            self.snap_to_current_targets();
        }
    }

    pub fn set_state(&mut self, next: NotchVisualState) {
        self.set_state_with_label(next, None);
    }

    pub fn set_state_with_label(&mut self, next: NotchVisualState, label: Option<&'static str>) {
        let prev = self.state;
        self.state = next;
        self.state_elapsed_secs = 0.0;

        if next != NotchVisualState::Hidden {
            self.render_state = next;
            self.status_label = label;
        }

        if matches!(next, NotchVisualState::Listening { .. })
            && !matches!(prev, NotchVisualState::Listening { .. })
        {
            self.elapsed_secs = 0.0;
            self.target_rms = 0.0;
        }

        let (stiffness, damping) = if next == NotchVisualState::Hidden {
            (COLLAPSE_SPRING_STIFFNESS, COLLAPSE_SPRING_DAMPING)
        } else {
            (EXPAND_SPRING_STIFFNESS, EXPAND_SPRING_DAMPING)
        };
        self.width.set_tuning(stiffness, damping);
        self.height.set_tuning(stiffness, damping);
        self.offset_y.set_tuning(stiffness, damping);

        let (w, h, o, y) = next.targets();
        self.width.set_target(w);
        self.height.set_target(h);
        self.opacity.set_target(o);
        self.offset_y.set_target(y);

        if self.reduced_motion {
            self.snap_to_current_targets();
        } else if next == NotchVisualState::Error {
            self.error_shake_x.snap(0.0);
            self.error_shake_x.impulse(260.0);
        } else {
            self.error_shake_x.set_target(0.0);
        }
    }

    /// Feeds live microphone RMS amplitude (`0.0..=1.0`) into the smoothed 7-bar envelope.
    pub fn push_rms(&mut self, rms: f32) {
        if !rms.is_finite() || rms <= 0.0 {
            return;
        }
        let perceptual = (rms * 5.0).sqrt().clamp(0.0, 1.0);
        self.target_rms = self.target_rms.max(perceptual);
    }

    pub fn step(&mut self, dt_secs: f32) {
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.min(0.1)
        } else {
            0.0
        };
        if dt == 0.0 {
            return;
        }

        self.state_elapsed_secs += dt;

        match self.state {
            NotchVisualState::Done if self.state_elapsed_secs >= DONE_AUTO_DISMISS_SECS => {
                self.set_state(NotchVisualState::Hidden);
            }
            NotchVisualState::Error if self.state_elapsed_secs >= ERROR_AUTO_DISMISS_SECS => {
                self.set_state(NotchVisualState::Hidden);
            }
            _ => {}
        }

        if matches!(self.state, NotchVisualState::Listening { .. }) {
            self.elapsed_secs += dt;
        }
        if self.state == NotchVisualState::Thinking && !self.reduced_motion {
            self.thinking_phase = (self.thinking_phase + dt * 4.4) % TAU;
        }

        if self.reduced_motion {
            self.snap_to_current_targets();
        } else {
            self.width.step(dt);
            self.height.step(dt);
            self.opacity.step(dt);
            self.offset_y.step(dt);
            self.error_shake_x.step(dt);
        }

        self.step_waveform(dt);
    }

    /// Returns `false` once `Hidden` and all springs are settled so the Win32 timer stops (`0.00%` idle CPU).
    #[must_use]
    pub fn is_animating(&self) -> bool {
        if self.state != NotchVisualState::Hidden {
            return true;
        }
        !(self.width.is_settled(0.05)
            && self.height.is_settled(0.05)
            && self.opacity.is_settled(0.01)
            && self.offset_y.is_settled(0.05)
            && self.error_shake_x.is_settled(0.05))
    }

    #[must_use]
    pub const fn width_spring(&self) -> SpringValue {
        self.width
    }

    #[must_use]
    pub fn snapshot(&self) -> NotchFrameSnapshot {
        NotchFrameSnapshot {
            state: self.state,
            render_state: self.render_state,
            status_label: self.status_label,
            width_px: self.width.position.max(12.0),
            height_px: self.height.position.max(10.0),
            opacity: self.opacity.position.clamp(0.0, 1.0),
            offset_y_px: self.offset_y.position,
            error_shake_x: self.error_shake_x.position,
            thinking_phase: self.thinking_phase,
            elapsed_secs: self.elapsed_secs,
            bars: self.bars,
            reduced_motion: self.reduced_motion,
        }
    }

    fn snap_to_current_targets(&mut self) {
        let (w, h, o, y) = self.state.targets();
        self.width.snap(w);
        self.height.snap(h);
        self.opacity.snap(o);
        self.offset_y.snap(y);
        self.error_shake_x.snap(0.0);
        if !matches!(self.state, NotchVisualState::Listening { .. }) {
            self.bars = [0.0; WAVEFORM_BAR_COUNT];
            self.target_rms = 0.0;
        }
    }

    fn step_waveform(&mut self, dt: f32) {
        let attack = 1.0 - (-dt * 32.0).exp();
        let decay = 1.0 - (-dt * 11.0).exp();

        if matches!(self.state, NotchVisualState::Listening { .. }) {
            for (idx, bar) in self.bars.iter_mut().enumerate() {
                let env = BAR_ENVELOPE[idx];
                let desired = if self.reduced_motion {
                    (0.18 + 0.82 * self.target_rms * env).clamp(0.14, 1.0)
                } else {
                    let wave = 0.5 + 0.5 * (self.elapsed_secs * 6.8 - idx as f32 * 0.85).sin();
                    let shimmer = 0.5 + 0.5 * (self.elapsed_secs * 3.9 + idx as f32 * 0.55).sin();
                    let alive_floor = 0.16 + 0.08 * wave * env;
                    let voice_lift =
                        0.84 * self.target_rms * env * (0.70 + 0.22 * wave + 0.08 * shimmer);
                    (alive_floor + voice_lift).clamp(0.14, 1.0)
                };
                let coeff = if desired > *bar { attack } else { decay };
                *bar = (*bar + (desired - *bar) * coeff).clamp(0.0, 1.0);
            }
            self.target_rms *= (-dt * 7.5).exp();
            if self.target_rms < 0.002 {
                self.target_rms = 0.0;
            }
        } else if self.reduced_motion {
            self.bars = [0.0; WAVEFORM_BAR_COUNT];
            self.target_rms = 0.0;
        } else {
            for bar in &mut self.bars {
                *bar *= (-dt * 14.0).exp();
                if *bar < 0.002 {
                    *bar = 0.0;
                }
            }
            self.target_rms = 0.0;
        }
    }
}

/// Physical screen rectangle in Win32 virtual-desktop coordinates (may be negative on secondary monitors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[must_use]
    pub const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    #[must_use]
    pub const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }
}

/// Per-monitor geometry and effective DPI (`96` = 100%, `144` = 150%, `192` = 200%).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorBounds {
    pub full_rect: ScreenRect,
    pub work_rect: ScreenRect,
    pub dpi: u32,
}

/// Physical screen placement and surface dimensions for the layered Win32 overlay window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub padding_px: u32,
    pub dpi: u32,
}

impl OverlayRect {
    #[must_use]
    pub fn scale(self) -> f32 {
        dpi_scale(self.dpi)
    }
}

/// Converts a Win32 DPI value into a scale multiplier (`96 -> 1.0`, `144 -> 1.5`, `192 -> 2.0`).
#[must_use]
pub fn dpi_scale(dpi: u32) -> f32 {
    let effective = if dpi == 0 { 96 } else { dpi.clamp(48, 480) };
    effective as f32 / 96.0
}

/// Computes the physical screen placement and padded surface size for the native overlay.
#[must_use]
pub fn compute_overlay_rect(
    monitor: MonitorBounds,
    style: OverlayStyle,
    snapshot: &NotchFrameSnapshot,
) -> OverlayRect {
    let effective_dpi = if monitor.dpi == 0 {
        96
    } else {
        monitor.dpi.clamp(48, 480)
    };
    let scale = dpi_scale(effective_dpi);

    let padding_px = (OVERLAY_SHADOW_PADDING_LOGICAL * scale).round().max(4.0) as u32;
    let width = ((OVERLAY_MAX_CAPSULE_WIDTH_LOGICAL + 2.0 * OVERLAY_SHADOW_PADDING_LOGICAL) * scale)
        .round()
        .max(16.0) as u32;
    let height = ((OVERLAY_MAX_CAPSULE_HEIGHT_LOGICAL + 2.0 * OVERLAY_SHADOW_PADDING_LOGICAL)
        * scale)
        .round()
        .max(16.0) as u32;

    let half_capsule_h = snapshot.height_px * 0.5;
    let (anchor_rect, center_y) = match style {
        OverlayStyle::DynamicNotch => {
            let cy = monitor.full_rect.top
                + ((TOP_MARGIN_LOGICAL + half_capsule_h + snapshot.offset_y_px) * scale).round()
                    as i32;
            (monitor.full_rect, cy)
        }
        OverlayStyle::BottomPill => {
            let cy = monitor.work_rect.bottom
                - ((BOTTOM_PILL_MARGIN_LOGICAL + half_capsule_h + snapshot.offset_y_px) * scale)
                    .round() as i32;
            (monitor.work_rect, cy)
        }
    };

    let center_x = anchor_rect.left + (anchor_rect.width() / 2);
    let x = center_x - (width as i32 / 2);
    let y = center_y - (height as i32 / 2);

    OverlayRect {
        x,
        y,
        width,
        height,
        padding_px,
        dpi: effective_dpi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_obsidian_palette_and_waveform_color_ramp() {
        assert_eq!(NotchPalette::ISLAND_BG, Rgba8::rgba(0, 0, 0, 255));
        assert_eq!(NotchPalette::BADGE_SURFACE, Rgba8::rgba(28, 28, 30, 255));
        assert_eq!(NotchPalette::APPLE_RED, Rgba8::rgba(255, 69, 58, 255));
        assert_eq!(NotchPalette::APPLE_ORANGE, Rgba8::rgba(255, 159, 10, 255));
        assert_eq!(NotchPalette::APPLE_BLUE, Rgba8::rgba(10, 132, 255, 255));
        assert_eq!(NotchPalette::APPLE_GREEN, Rgba8::rgba(48, 209, 88, 255));

        assert_eq!(
            NotchPalette::waveform_bar_color(0.0),
            NotchPalette::WAVEFORM_BAR_TOP
        );
        assert_eq!(
            NotchPalette::waveform_bar_color(1.0),
            NotchPalette::APPLE_RED
        );
    }

    #[test]
    fn concentric_geometry_and_state_targets_follow_apple_hig() {
        assert_eq!(concentric_inner_radius(20.0, 6.0), 14.0);
        assert_eq!(concentric_inner_radius(22.0, 7.0), 15.0);
        assert_eq!(concentric_inner_radius(19.0, 5.5), 13.5);
        assert_eq!(concentric_inner_radius(4.0, 10.0), 0.0);

        let listening = NotchVisualState::Listening { locked: false };
        assert_eq!(listening.targets(), (228.0, 40.0, 1.0, 0.0));
        assert_eq!(
            listening.leading_badge_radius() * 2.0,
            LEADING_BADGE_DIAMETER_LOGICAL
        );

        let locked = NotchVisualState::Listening { locked: true };
        assert_eq!(locked.targets(), (252.0, 44.0, 1.0, 0.0));
        assert_eq!(locked.leading_badge_radius(), 15.0);
        assert_eq!(locked.compact_label(), "Locked");

        assert_eq!(
            NotchVisualState::Thinking.targets(),
            (154.0, 38.0, 1.0, 0.0)
        );
        assert_eq!(NotchVisualState::Thinking.compact_label(), "Thinking");
        assert_eq!(NotchVisualState::Done.targets(), (136.0, 38.0, 1.0, 0.0));
        assert_eq!(NotchVisualState::Done.compact_label(), "Done");
        assert_eq!(NotchVisualState::Error.targets(), (158.0, 38.0, 1.0, 0.0));
        assert_eq!(NotchVisualState::Error.compact_label(), "Error");

        let (hw, hh, ho, _) = NotchVisualState::Hidden.targets();
        assert_eq!((hw, hh, ho), (84.0, 12.0, 0.0));
    }

    #[test]
    fn format_elapsed_timer_produces_fixed_tabular_strings() {
        assert_eq!(format_elapsed_timer(0.0), "0:00");
        assert_eq!(format_elapsed_timer(-2.5), "0:00");
        assert_eq!(format_elapsed_timer(f32::NAN), "0:00");
        assert_eq!(format_elapsed_timer(4.9), "0:04");
        assert_eq!(format_elapsed_timer(9.1), "0:09");
        assert_eq!(format_elapsed_timer(60.0), "1:00");
        assert_eq!(format_elapsed_timer(83.4), "1:23");
    }

    #[test]
    fn elastic_expand_switches_to_critically_damped_collapse_and_stops_idle_cpu() {
        let mut anim = NotchAnimator::new(false);
        assert!(!anim.is_animating(), "initial hidden state must use 0% CPU");

        // Expand uses elastic spring tuning (~4% bounce)
        anim.set_state(NotchVisualState::Listening { locked: false });
        assert_eq!(anim.width_spring().stiffness, EXPAND_SPRING_STIFFNESS);
        assert_eq!(anim.width_spring().damping, EXPAND_SPRING_DAMPING);

        let mut max_width = 0.0_f32;
        for _ in 0..45 {
            anim.step(1.0 / 60.0);
            max_width = max_width.max(anim.snapshot().width_px);
        }
        assert!(
            max_width > 228.0,
            "elastic expand should produce subtle Apple overshoot above 228px, got {max_width}"
        );

        // Done with optional custom label ("Copied") auto-dismisses after ~0.70s
        anim.set_state_with_label(NotchVisualState::Done, Some("Copied"));
        assert_eq!(anim.snapshot().effective_label(), "Copied");
        for _ in 0..45 {
            anim.step(1.0 / 60.0);
        }
        assert_eq!(anim.state(), NotchVisualState::Hidden);
        // Collapse switches to critically-damped exit spring
        assert_eq!(anim.width_spring().stiffness, COLLAPSE_SPRING_STIFFNESS);
        assert_eq!(anim.width_spring().damping, COLLAPSE_SPRING_DAMPING);

        for _ in 0..90 {
            anim.step(1.0 / 60.0);
        }
        assert!(!anim.is_animating(), "hidden settled state must stop timer");
        assert_eq!(anim.snapshot().opacity, 0.0);

        // Error shakes and auto-dismisses after ~1.80s
        anim.set_state_with_label(NotchVisualState::Error, Some("Blocked"));
        assert_eq!(anim.snapshot().effective_label(), "Blocked");
        anim.step(1.0 / 60.0);
        assert!(anim.snapshot().error_shake_x.abs() > 0.5);
        for _ in 0..120 {
            anim.step(1.0 / 60.0);
        }
        assert_eq!(anim.state(), NotchVisualState::Hidden);
    }

    #[test]
    fn seven_bar_waveform_reacts_to_rms_and_respects_reduced_motion() {
        let mut anim = NotchAnimator::new(false);
        anim.set_state(NotchVisualState::Listening { locked: false });
        assert_eq!(anim.snapshot().bars.len(), 7);
        for _ in 0..10 {
            anim.step(1.0 / 60.0);
        }
        let quiet_peak = anim.snapshot().bars.iter().copied().fold(0.0_f32, f32::max);

        for _ in 0..5 {
            anim.push_rms(0.45);
            anim.step(1.0 / 60.0);
        }
        let loud_peak = anim.snapshot().bars.iter().copied().fold(0.0_f32, f32::max);
        assert!(loud_peak > quiet_peak + 0.25);
        assert!(anim
            .snapshot()
            .bars
            .iter()
            .all(|&b| (0.0..=1.0).contains(&b)));

        let mut reduced = NotchAnimator::new(true);
        reduced.set_state(NotchVisualState::Listening { locked: true });
        assert_eq!(reduced.snapshot().width_px, 252.0);
        assert_eq!(reduced.snapshot().opacity, 1.0);
        reduced.set_state(NotchVisualState::Error);
        reduced.step(1.0 / 60.0);
        assert_eq!(reduced.snapshot().error_shake_x, 0.0);
        reduced.set_state(NotchVisualState::Hidden);
        assert!(!reduced.is_animating());
    }

    #[test]
    fn per_monitor_v2_dpi_hugs_top_bezel_and_handles_negative_coords() {
        let mut anim = NotchAnimator::new(true);
        anim.set_state(NotchVisualState::Listening { locked: false });
        let snap = anim.snapshot();

        let m100 = MonitorBounds {
            full_rect: ScreenRect::new(0, 0, 1920, 1080),
            work_rect: ScreenRect::new(0, 0, 1920, 1040),
            dpi: 96,
        };
        let r100_notch = compute_overlay_rect(m100, OverlayStyle::DynamicNotch, &snap);
        let r100_pill = compute_overlay_rect(m100, OverlayStyle::BottomPill, &snap);

        assert_eq!(r100_notch.x + (r100_notch.width as i32 / 2), 960);
        // Capsule top at 100% DPI sits at TOP_MARGIN_LOGICAL (6px) from screen top
        let capsule_top_y =
            r100_notch.y + (r100_notch.height as i32 / 2) - (snap.height_px as i32 / 2);
        assert_eq!(capsule_top_y, TOP_MARGIN_LOGICAL as i32);

        // BottomPill capsule bottom sits 24px above taskbar work_rect.bottom
        let pill_bottom_y =
            r100_pill.y + (r100_pill.height as i32 / 2) + (snap.height_px as i32 / 2);
        assert_eq!(pill_bottom_y, 1040 - BOTTOM_PILL_MARGIN_LOGICAL as i32);

        let r150 = compute_overlay_rect(
            MonitorBounds { dpi: 144, ..m100 },
            OverlayStyle::DynamicNotch,
            &snap,
        );
        let r200 = compute_overlay_rect(
            MonitorBounds { dpi: 192, ..m100 },
            OverlayStyle::DynamicNotch,
            &snap,
        );
        assert!(r150.width > r100_notch.width);
        assert_eq!(r200.width, r100_notch.width * 2);
        assert_eq!(r200.height, r100_notch.height * 2);

        let m_left = MonitorBounds {
            full_rect: ScreenRect::new(-1920, -200, 0, 880),
            work_rect: ScreenRect::new(-1920, -200, 0, 840),
            dpi: 120,
        };
        let r_left = compute_overlay_rect(m_left, OverlayStyle::DynamicNotch, &snap);
        assert_eq!(r_left.x + (r_left.width as i32 / 2), -960);
    }
}
