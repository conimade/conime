//! Shared keyframe/easing helpers for all Windows popup animations.
//!
//! Every transition is expressed as a small normalized keyframe track
//! (`time` in 0..=1, `value`, and the easing used to reach that keyframe).
//! Sampling a track at 0 and 1 is exact, and intermediate phases use curves
//! with matching velocity (ease-out into the next phase) so separate
//! animation stages join without a visible snap.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    EaseInQuad,
    EaseOutQuad,
    EaseInCubic,
    EaseOutCubic,
    EaseInOutQuad,
    EaseInOutCubic,
    EaseInOutSine,
    EaseOutBack,
}

impl Easing {
    pub fn apply(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseInQuad => t * t,
            Easing::EaseOutQuad => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInCubic => t * t * t,
            Easing::EaseOutCubic => {
                let inv = 1.0 - t;
                1.0 - inv * inv * inv
            }
            Easing::EaseInOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Easing::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Easing::EaseInOutSine => -(std::f64::consts::PI * t).cos() * 0.5 + 0.5,
            Easing::EaseOutBack => {
                const C1: f64 = 1.70158;
                const C3: f64 = C1 + 1.0;
                let inv = t - 1.0;
                1.0 + C3 * inv * inv * inv + C1 * inv * inv
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Keyframe {
    pub time: f64,
    pub value: f64,
    pub easing: Easing,
}

pub const fn keyframe(time: f64, value: f64, easing: Easing) -> Keyframe {
    Keyframe { time, value, easing }
}

/// Evaluate a normalized keyframe track at `t` (clamped to 0..=1).
pub fn sample_keyframes(frames: &[Keyframe], t: f64) -> f64 {
    if frames.is_empty() {
        return 0.0;
    }
    let t = t.clamp(0.0, 1.0);
    if t <= frames[0].time {
        return frames[0].value;
    }
    for pair in frames.windows(2) {
        let previous = pair[0];
        let next = pair[1];
        if t <= next.time {
            let span = (next.time - previous.time).max(1e-9);
            let local = ((t - previous.time) / span).clamp(0.0, 1.0);
            let eased = next.easing.apply(local);
            return previous.value + (next.value - previous.value) * eased;
        }
    }
    frames[frames.len() - 1].value
}

/// Mix two COLORREF values channel-by-channel (alpha is ignored).
pub fn blend_color(from: u32, to: u32, t: f64) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let a = ((from >> shift) & 0xFF) as f64;
        let b = ((to >> shift) & 0xFF) as f64;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    mix(0) | (mix(8) << 8) | (mix(16) << 16)
}

/// Popup show fade: fast, decelerating reveal that settles gently into 100%.
pub const POPUP_SHOW_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.42, 0.68, Easing::EaseOutCubic),
    keyframe(0.74, 0.92, Easing::EaseOutQuad),
    keyframe(0.90, 0.985, Easing::EaseOutQuad),
    keyframe(1.0, 1.0, Easing::EaseOutQuad),
];

/// Popup hide fade: soft departure (no sudden first-frame drop), crisp finish.
pub const POPUP_HIDE_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 1.0, Easing::Linear),
    keyframe(0.22, 0.92, Easing::EaseInOutSine),
    keyframe(0.62, 0.48, Easing::EaseInOutCubic),
    keyframe(1.0, 0.0, Easing::EaseInQuad),
];

/// Returns a 0..1 alpha factor for a popup fade at normalized progress.
pub fn popup_fade_factor(progress: f64, showing: bool) -> f64 {
    let raw = if showing {
        sample_keyframes(POPUP_SHOW_FRAMES, progress)
    } else {
        sample_keyframes(POPUP_HIDE_FRAMES, progress)
    };
    raw.clamp(0.0, 1.0)
}

/// Column/row sweep: slight ease-in, strong middle, soft deceleration.
pub const SWEEP_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.16, 0.09, Easing::EaseInQuad),
    keyframe(0.50, 0.70, Easing::EaseInOutCubic),
    keyframe(0.80, 0.955, Easing::EaseOutCubic),
    keyframe(1.0, 1.0, Easing::EaseOutQuad),
];

pub fn sweep_progress(progress: f64) -> f64 {
    sample_keyframes(SWEEP_FRAMES, progress).clamp(0.0, 1.0)
}

/// Selection highlight reveal after the row sweep completes: soft fade-in
/// with a tiny scale overshoot so the hand-off has no hard cut.
pub const SELECTION_REVEAL_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.45, 0.72, Easing::EaseOutCubic),
    keyframe(0.78, 1.03, Easing::EaseOutQuad),
    keyframe(1.0, 1.0, Easing::EaseInOutSine),
];

pub fn selection_reveal(progress: f64) -> f64 {
    sample_keyframes(SELECTION_REVEAL_FRAMES, progress).clamp(0.0, 1.0)
}

/// Old fills fade after the selection appears (progress 0 -> 1).
pub const FILL_SETTLE_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.35, 0.46, Easing::EaseOutCubic),
    keyframe(1.0, 1.0, Easing::EaseInOutSine),
];

pub fn fill_settle(progress: f64) -> f64 {
    sample_keyframes(FILL_SETTLE_FRAMES, progress).clamp(0.0, 1.0)
}

/// Highlight movement when the selected cell changes (Tab / arrow / long-press).
pub const HIGHLIGHT_MOVE_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.30, 0.56, Easing::EaseOutCubic),
    keyframe(0.72, 0.94, Easing::EaseInOutCubic),
    keyframe(1.0, 1.0, Easing::EaseOutQuad),
];

pub fn highlight_move(progress: f64) -> f64 {
    sample_keyframes(HIGHLIGHT_MOVE_FRAMES, progress).clamp(0.0, 1.0)
}

/// Send-off scale: grows to `scale_percent` with a tiny overshoot, then
/// settles at the exact target scale with zero velocity into the flight.
pub const SCALE_UP_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.50, 0.82, Easing::EaseOutCubic),
    keyframe(0.80, 1.05, Easing::EaseOutQuad),
    keyframe(1.0, 1.0, Easing::EaseInOutSine),
];

pub fn scale_phase_factor(progress: f64) -> f64 {
    sample_keyframes(SCALE_UP_FRAMES, progress)
}

/// Flight path parameter: soft acceleration out of the cell and soft landing.
pub const FLIGHT_PATH_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.14, 0.055, Easing::EaseInQuad),
    keyframe(0.42, 0.43, Easing::EaseInOutCubic),
    keyframe(0.76, 0.87, Easing::EaseOutCubic),
    keyframe(1.0, 1.0, Easing::EaseInOutSine),
];

pub fn flight_path_progress(progress: f64) -> f64 {
    sample_keyframes(FLIGHT_PATH_FRAMES, progress).clamp(0.0, 1.0)
}

/// Flight scale relative to the maximum scale: short inertia pulse at launch,
/// hold, then an eased shrink with an ease-in tail.
pub fn flight_scale_factor(progress: f64, max_scale: f64) -> f64 {
    let end_ratio = (0.02 / max_scale.max(0.02)).clamp(0.001, 1.0);
    let frames = [
        keyframe(0.0, 1.0, Easing::Linear),
        keyframe(0.10, 1.055, Easing::EaseInOutSine),
        keyframe(0.24, 1.0, Easing::EaseInOutSine),
        keyframe(0.58, 1.0, Easing::Linear),
        keyframe(0.78, 0.84, Easing::EaseInOutSine),
        keyframe(1.0, end_ratio, Easing::EaseInCubic),
    ];
    max_scale * sample_keyframes(&frames, progress)
}

/// Virtual-key highlight pop: grow the cell briefly, then settle.
pub const KEY_POP_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 1.0, Easing::Linear),
    keyframe(0.34, 0.86, Easing::EaseOutBack),
    keyframe(1.0, 1.0, Easing::EaseOutBack),
];

/// Virtual-key color fade: smooth cross-fade between previous and new color.
pub const KEY_COLOR_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.35, 0.68, Easing::EaseOutCubic),
    keyframe(1.0, 1.0, Easing::EaseInOutSine),
];

/// Connecting arrow reveal: grows out from the previous key to the next key.
pub const ARROW_DRAW_FRAMES: &[Keyframe] = &[
    keyframe(0.0, 0.0, Easing::Linear),
    keyframe(0.25, 0.34, Easing::EaseInOutSine),
    keyframe(0.70, 0.88, Easing::EaseOutCubic),
    keyframe(1.0, 1.0, Easing::EaseOutQuad),
];

pub fn key_pop_scale(progress: f64) -> f64 {
    sample_keyframes(KEY_POP_FRAMES, progress)
}

pub fn key_color_mix(progress: f64) -> f64 {
    sample_keyframes(KEY_COLOR_FRAMES, progress).clamp(0.0, 1.0)
}

pub fn arrow_draw_progress(progress: f64) -> f64 {
    sample_keyframes(ARROW_DRAW_FRAMES, progress).clamp(0.0, 1.0)
}
