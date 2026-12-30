// SPDX-License-Identifier: Apache-2.0
//! Pure-Rust native motion physics and easing primitives for `daimon-daemon`.
//!
//! Implements the mathematical building blocks defined in `docs/MOTION_SPEC.md`:
//! - Exact analytical critically damped spring (`CriticallyDampedSpring`)
//! - Fast-typing snap threshold (`< 60 ms`) to eliminate ghosting during rapid input
//! - Same-line caret-follow glide eligibility predicate
//! - Sinusoidal preedit caret breathing opacity (`[0.25, 1.0]`, ~1.05 s period)
//! - Cubic ease-out and auxiliary scanning shimmer phase

use std::f32::consts::TAU;

/// Inter-keystroke interval threshold below which spring interpolation snaps
/// immediately to the target state to guarantee zero ghosting.
pub const FAST_TYPING_SNAP_MS: u64 = 60;

/// Sinusoidal breathing cycle period for the preedit caret (seconds).
/// Retained for optional subtle indicator modes; the preedit caret itself stays solid.
#[allow(dead_code)]
pub const CARET_BREATH_PERIOD_SECS: f32 = 1.05;

/// Scanning shimmer cycle period for the loading auxiliary slot (seconds).
pub const SHIMMER_CYCLE_SECS: f32 = 0.90;

/// Exact analytical critically damped spring (damping ratio zeta = 1.0).
///
/// Solves `x'' + 2 * omega * x' + omega^2 * (x - target) = 0` in closed form,
/// making it unconditionally stable for arbitrary positive `dt_secs` without
/// overshoot from rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CriticallyDampedSpring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub omega: f32,
}

impl CriticallyDampedSpring {
    /// Creates a settled spring at `initial` with natural angular frequency `omega` (rad/s).
    pub fn new(initial: f32, omega: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            omega: if omega.is_finite() && omega > 0.0 {
                omega
            } else {
                38.0
            },
        }
    }

    /// Updates the target position while preserving current position and velocity.
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Advances the spring state by `dt_secs` seconds and returns the updated value.
    pub fn step(&mut self, dt_secs: f32) -> f32 {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return self.value;
        }
        if !self.omega.is_finite() || self.omega <= 0.0 {
            self.snap();
            return self.value;
        }

        let offset = self.value - self.target;
        let coeff = self.velocity + self.omega * offset;
        let decay = (-self.omega * dt_secs).exp();

        let next_offset = (offset + coeff * dt_secs) * decay;
        let next_velocity = (self.velocity - self.omega * coeff * dt_secs) * decay;

        self.value = self.target + next_offset;
        self.velocity = next_velocity;
        self.value
    }

    /// Immediately converges the spring to `target` with zero velocity.
    pub fn snap(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }

    /// Returns `true` when both position error and normalized velocity are within `eps`.
    pub fn is_settled(&self, eps: f32) -> bool {
        let threshold = if eps.is_finite() && eps > 0.0 {
            eps
        } else {
            0.001
        };
        let pos_err = (self.value - self.target).abs();
        let vel_err = (self.velocity / self.omega.max(1.0)).abs();
        pos_err <= threshold && vel_err <= threshold
    }
}

/// Returns `true` when consecutive keystrokes arrive faster than `FAST_TYPING_SNAP_MS`
/// (`< 60 ms`), signaling non-essential springs to snap immediately.
pub fn should_snap_fast_typing(elapsed_ms: u64) -> bool {
    elapsed_ms < FAST_TYPING_SNAP_MS
}

/// Returns `true` only when the candidate window moves a short distance on the same line
/// (`|dx| <= 160`, `|dy| <= 12`, and non-zero displacement). Line wraps and window switches
/// return `false` so the window snaps cleanly to the new caret anchor.
pub fn should_glide_caret(prev_x: i32, prev_y: i32, next_x: i32, next_y: i32) -> bool {
    let dx = (next_x as i64) - (prev_x as i64);
    let dy = (next_y as i64) - (prev_y as i64);
    dx.abs() <= 160 && dy.abs() <= 12 && (dx != 0 || dy != 0)
}

/// Computes smooth sinusoidal breathing opacity in `[0.25, 1.0]` with a ~1.05 s period.
/// Starts at `1.0` when `elapsed_secs == 0.0`.
#[allow(dead_code)]
pub fn caret_breath_alpha(elapsed_secs: f32) -> f32 {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 1.0;
    }
    let phase = (elapsed_secs / CARET_BREATH_PERIOD_SECS) * TAU;
    let wave = 0.5 * (phase.cos() + 1.0);
    (0.25 + 0.75 * wave).clamp(0.25, 1.0)
}

/// Cubic ease-out curve mapping `[0.0, 1.0]` to `[0.0, 1.0]`.
pub fn ease_out_cubic(t: f32) -> f32 {
    if !t.is_finite() {
        return 0.0;
    }
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

/// Normalized scanning shimmer phase in `[0.0, 1.0)` repeating every 900 ms.
pub fn shimmer_phase(elapsed_secs: f32) -> f32 {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 0.0;
    }
    let wrapped = (elapsed_secs % SHIMMER_CYCLE_SECS) / SHIMMER_CYCLE_SECS;
    if wrapped >= 1.0 || wrapped < 0.0 {
        0.0
    } else {
        wrapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_monotonically_and_snaps() {
        let mut spring = CriticallyDampedSpring::new(0.0, 38.0);
        assert!(spring.is_settled(0.1));

        spring.set_target(100.0);
        assert!(!spring.is_settled(0.5));

        let mut prev = spring.value;
        for _ in 0..25 {
            let cur = spring.step(0.016);
            // Critically damped spring starting from rest must not overshoot target.
            assert!(cur >= prev - 1e-4);
            assert!(cur <= 100.0 + 1e-4);
            prev = cur;
        }
        assert!(spring.is_settled(0.25));
        assert!((spring.value - 100.0).abs() < 0.25);

        spring.set_target(250.0);
        spring.step(0.016);
        assert!(!spring.is_settled(0.5));
        spring.snap();
        assert_eq!(spring.value, 250.0);
        assert_eq!(spring.velocity, 0.0);
        assert!(spring.is_settled(0.001));
    }

    #[test]
    fn fast_typing_snap_threshold_at_60ms() {
        assert_eq!(FAST_TYPING_SNAP_MS, 60);
        assert!(should_snap_fast_typing(0));
        assert!(should_snap_fast_typing(25));
        assert!(should_snap_fast_typing(59));
        assert!(!should_snap_fast_typing(60));
        assert!(!should_snap_fast_typing(120));
    }

    #[test]
    fn caret_glide_distinguishes_same_line_wrap_and_window_switch() {
        // Same-line small steps glide.
        assert!(should_glide_caret(200, 300, 224, 300));
        assert!(should_glide_caret(200, 300, 360, 312));
        assert!(should_glide_caret(200, 300, 40, 288));

        // Stationary caret does not trigger glide.
        assert!(!should_glide_caret(200, 300, 200, 300));

        // Line wrap (|dy| > 12) snaps.
        assert!(!should_glide_caret(200, 300, 210, 324));
        assert!(!should_glide_caret(200, 300, 200, 280));

        // Window switch or far jump (|dx| > 160) snaps.
        assert!(!should_glide_caret(200, 300, 361, 300));
        assert!(!should_glide_caret(200, 300, 1000, 600));
        assert!(!should_glide_caret(i32::MIN, 0, i32::MAX, 0));
    }

    #[test]
    fn caret_breath_alpha_stays_within_bounds_and_oscillates() {
        let mut min_a = f32::INFINITY;
        let mut max_a = f32::NEG_INFINITY;
        for step in 0..=210 {
            let t = (step as f32) * 0.01;
            let a = caret_breath_alpha(t);
            assert!((0.25..=1.0).contains(&a), "alpha out of range at t={t}: {a}");
            min_a = min_a.min(a);
            max_a = max_a.max(a);
        }
        assert!((caret_breath_alpha(0.0) - 1.0).abs() < 1e-5);
        assert!(min_a < 0.26);
        assert!(max_a > 0.99);
        assert!((caret_breath_alpha(CARET_BREATH_PERIOD_SECS * 0.5) - 0.25).abs() < 1e-4);
        assert!((caret_breath_alpha(CARET_BREATH_PERIOD_SECS) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn ease_out_cubic_endpoints_and_clamping() {
        assert_eq!(ease_out_cubic(-1.0), 0.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(2.5), 1.0);
        assert_eq!(ease_out_cubic(f32::NAN), 0.0);
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-5);
    }

    #[test]
    fn shimmer_phase_stays_normalized_and_periodic() {
        assert_eq!(shimmer_phase(-0.5), 0.0);
        assert_eq!(shimmer_phase(0.0), 0.0);
        assert_eq!(shimmer_phase(f32::NAN), 0.0);
        for i in 0..200 {
            let t = (i as f32) * 0.017;
            let p = shimmer_phase(t);
            assert!((0.0..1.0).contains(&p), "shimmer phase out of range at t={t}: {p}");
        }
        let half = shimmer_phase(SHIMMER_CYCLE_SECS * 0.5);
        assert!((half - 0.5).abs() < 1e-4);
    }
}
