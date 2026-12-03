//! First-class GPUI motion primitives, easing curves, and choreography timings for Zydra.
//!
//! Every easing curve returns values strictly within `[0.0, 1.0]` to satisfy GPUI's
//! `AnimationElement` debug invariants while still delivering crisp editorial deceleration,
//! staggered card entrances, living status halos, and tactile tap ripples.

use gpui::Animation;
use std::f32::consts::PI;
use std::time::Duration;

/// Canonical motion timing constants calibrated for responsive native macOS desktop feel.
pub struct ZydraMotion;

impl ZydraMotion {
    /// Crisp macOS micro-interaction feedback (toolbar button, segmented switch).
    pub const DESKTOP_FAST: Duration = Duration::from_millis(120);
    /// Native Command Palette `⌘K` and modal scale/fade pop.
    pub const COMMAND_PALETTE: Duration = Duration::from_millis(150);
    /// Sidebar / Inspector / Bottom Console panel reveal transition.
    pub const DESKTOP_PANEL: Duration = Duration::from_millis(165);
    /// Micro-interaction feedback (pill state shift, focus border).
    pub const FAST: Duration = Duration::from_millis(140);
    /// Standard panel/tab transition.
    pub const STANDARD: Duration = Duration::from_millis(180);
    /// Right drawer & terminal view transitions.
    pub const DRAWER: Duration = Duration::from_millis(175);
    /// Subtle entrance fade (kept crisp & short for desktop, never slow web-hero swoops).
    pub const ENTRANCE: Duration = Duration::from_millis(180);
    /// Animated RAM budget & boot latency progress bars.
    pub const PROGRESS: Duration = Duration::from_millis(280);
    /// Tactile touch/tap ripple ring over the virtual Android device canvas.
    pub const RIPPLE: Duration = Duration::from_millis(380);
    /// Continuous breathing pulse on live status halos (Sprout / Sunbeam / Ember).
    pub const PULSE_STATUS: Duration = Duration::from_millis(1800);
    /// Continuous magnetic ring pulse while dragging an APK over a drop target.
    pub const PULSE_DROPZONE: Duration = Duration::from_millis(1200);

    /// Tight desktop stagger offset (used sparingly).
    pub const STAGGER_STEP_MS: u64 = 18;
    /// Cap stagger delay so large 16-20 instance fleets stay snappy.
    pub const MAX_STAGGER_MS: u64 = 110;
}

/// Smooth cubic deceleration: fast start, serene landing. Always in `[0.0, 1.0]`.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let inv = 1.0 - x;
    (1.0 - inv * inv * inv).clamp(0.0, 1.0)
}

/// Editorial quintic deceleration: authoritative swift entry with ultra-smooth settle.
#[inline]
pub fn ease_out_quint(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let inv = 1.0 - x;
    (1.0 - inv * inv * inv * inv * inv).clamp(0.0, 1.0)
}

/// Symmetric cubic ease-in-out for tab transitions and progress sweeps.
#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        (4.0 * x * x * x).clamp(0.0, 1.0)
    } else {
        let p = -2.0 * x + 2.0;
        (1.0 - (p * p * p) / 2.0).clamp(0.0, 1.0)
    }
}

/// Critically damped spring-settle curve strictly bounded in `[0.0, 1.0]`.
///
/// Exact endpoints: `spring_settle(0.0) == 0.0` and `spring_settle(1.0) == 1.0`.
#[inline]
pub fn spring_settle(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // Normalized critically damped response: 1 - (1 + k*t) * e^(-k*t)
    const K: f32 = 6.5;
    let raw = 1.0 - (1.0 + K * x) * (-K * x).exp();
    let norm = 1.0 - (1.0 + K) * (-K).exp();
    (raw / norm).clamp(0.0, 1.0)
}

/// Smooth sinusoidal breathing wave in `[0.0, 1.0]`: `0 -> 1 -> 0` over one full cycle.
#[inline]
pub fn pulse_wave(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    (0.5 - 0.5 * (2.0 * PI * x).cos()).clamp(0.0, 1.0)
}

/// Linear interpolation helper.
#[inline]
pub fn lerp(start: f32, end: f32, t: f32) -> f32 {
    start + (end - start) * t
}

/// Computes staggered item progress in `[0.0, 1.0]` given a linear timeline `delta`
/// across an entrance animation whose total duration includes `delay_ms + item_duration_ms`.
pub fn stagger_progress(linear_delta: f32, stagger_index: usize) -> f32 {
    let delay_ms = ((stagger_index as u64) * ZydraMotion::STAGGER_STEP_MS)
        .min(ZydraMotion::MAX_STAGGER_MS) as f32;
    let item_ms = ZydraMotion::ENTRANCE.as_millis() as f32;
    let total_ms = delay_ms + item_ms;
    let elapsed_ms = linear_delta.clamp(0.0, 1.0) * total_ms;
    if elapsed_ms <= delay_ms {
        0.0
    } else {
        ease_out_quint(((elapsed_ms - delay_ms) / item_ms).clamp(0.0, 1.0))
    }
}

/// Total duration for an item staggered at `stagger_index`.
pub fn staggered_duration(stagger_index: usize) -> Duration {
    let delay_ms =
        ((stagger_index as u64) * ZydraMotion::STAGGER_STEP_MS).min(ZydraMotion::MAX_STAGGER_MS);
    ZydraMotion::ENTRANCE + Duration::from_millis(delay_ms)
}

/// Staggered oneshot entrance animation for Fleet cards and hero stat blocks.
///
/// The easing itself applies the exact stagger delay and `ease_out_quint` curve, so the
/// animator closure receives the item's ready-to-use `0.0..=1.0` eased progress!
pub fn entrance_animation(stagger_index: usize) -> Animation {
    Animation::new(staggered_duration(stagger_index))
        .with_easing(move |delta| stagger_progress(delta, stagger_index))
}

/// Smooth tab/drawer transition animation using `spring_settle`.
pub fn drawer_transition_animation() -> Animation {
    Animation::new(ZydraMotion::DRAWER).with_easing(spring_settle)
}

/// Smooth progress bar fill animation for RAM budget & boot latency bars.
pub fn progress_animation() -> Animation {
    Animation::new(ZydraMotion::PROGRESS).with_easing(ease_out_cubic)
}

/// Infinite continuous pulse animation for active status halos & live indicators.
pub fn status_pulse_animation() -> Animation {
    Animation::new(ZydraMotion::PULSE_STATUS)
        .repeat()
        .with_easing(pulse_wave)
}

/// Infinite subtle pulse animation for magnetic APK drag-and-drop highlight borders.
pub fn dropzone_pulse_animation() -> Animation {
    Animation::new(ZydraMotion::PULSE_DROPZONE)
        .repeat()
        .with_easing(pulse_wave)
}

/// Fast expanding tap-ripple animation over the Focus Player device canvas.
pub fn ripple_animation() -> Animation {
    Animation::new(ZydraMotion::RIPPLE).with_easing(ease_out_cubic)
}

/// Crisp `165ms` native desktop panel reveal (Sidebar, Inspector, Bottom Console).
pub fn desktop_panel_animation() -> Animation {
    Animation::new(ZydraMotion::DESKTOP_PANEL).with_easing(ease_out_cubic)
}

/// Snappy `150ms` Command Palette (`⌘K`) & dialog reveal.
pub fn command_palette_animation() -> Animation {
    Animation::new(ZydraMotion::COMMAND_PALETTE).with_easing(spring_settle)
}

/// Crisp native macOS text-input blinking caret cadence (`1000ms`, square-ish pulse in `[0.0, 1.0]`).
pub fn caret_blink_animation() -> Animation {
    Animation::new(Duration::from_millis(1000))
        .repeat()
        .with_easing(|t| if t < 0.52 { 1.0 } else { 0.0 })
}
