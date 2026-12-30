// SPDX-License-Identifier: Apache-2.0
//! Core layout constants, easing curves, perspective tilt projection, and window
//! shape geometry ported from PanelUI into pure Rust.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;

pub const DESIGN_WIDTH: f32 = 1010.0;
pub const DESIGN_HEIGHT: f32 = 700.0;
pub const DEFAULT_BLUR_RADIUS: f32 = 54.0;

pub const SECTION_COUNT: usize = 7;
pub const RAIL_BTN_COUNT: usize = SECTION_COUNT + 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundedBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub diameter: i32,
}

impl RoundedBounds {
    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

pub fn pixel_bounds(mn: (f32, f32), mx: (f32, f32), radius: f32) -> RoundedBounds {
    RoundedBounds {
        left: mn.0.round() as i32,
        top: mn.1.round() as i32,
        right: mx.0.round() as i32,
        bottom: mx.1.round() as i32,
        diameter: (radius * 2.0).round() as i32,
    }
}

/// Centered coordinates with positive depth pointing away from the viewer.
/// The symmetric 2x2 numerator foreshortens only the direction of rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelProjection {
    pub xx: f32,
    pub xy: f32,
    pub yy: f32,
    pub depth_x: f32,
    pub depth_y: f32,
}

impl Default for PanelProjection {
    fn default() -> Self {
        Self {
            xx: 1.0,
            xy: 0.0,
            yy: 1.0,
            depth_x: 0.0,
            depth_y: 0.0,
        }
    }
}

impl PanelProjection {
    pub fn forward(&self, p: (f32, f32)) -> (f32, f32) {
        let w = 1.0 + self.depth_x * p.0 + self.depth_y * p.1;
        if w.abs() < 1e-6 {
            return p;
        }
        (
            (self.xx * p.0 + self.xy * p.1) / w,
            (self.xy * p.0 + self.yy * p.1) / w,
        )
    }

    pub fn inverse(&self, p: (f32, f32)) -> (f32, f32) {
        let x = self.yy * p.0 - self.xy * p.1;
        let y = self.xx * p.1 - self.xy * p.0;
        let w = self.xx * self.yy - self.xy * self.xy - self.depth_x * x - self.depth_y * y;
        if w.abs() < 1e-6 {
            return p;
        }
        (x / w, y / w)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowShape {
    pub panel: RoundedBounds,
    pub rail: RoundedBounds,
    pub projection: PanelProjection,
    pub hints: [RoundedBounds; RAIL_BTN_COUNT],
}

impl WindowShape {
    pub fn tilted(&self) -> bool {
        self.projection.depth_x != 0.0 || self.projection.depth_y != 0.0
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.panel.left + self.panel.right) as f32 * 0.5,
            (self.panel.top + self.panel.bottom) as f32 * 0.5,
        )
    }

    pub fn map(&self, point: (f32, f32), inverse: bool) -> (f32, f32) {
        if !self.tilted() {
            return point;
        }
        let center = self.center();
        let local = (point.0 - center.0, point.1 - center.1);
        let mapped = if inverse {
            self.projection.inverse(local)
        } else {
            self.projection.forward(local)
        };
        (center.0 + mapped.0, center.1 + mapped.1)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn from_min_max(mn: (f32, f32), mx: (f32, f32)) -> Self {
        Self {
            x: mn.0,
            y: mn.1,
            w: (mx.0 - mn.0).max(0.0),
            h: (mx.1 - mn.1).max(0.0),
        }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn rounded(&self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: r,
            radiusY: r,
        }
    }
}

#[inline]
pub fn saturate(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Frame-rate independent exponential smoothing toward `target`.
#[inline]
pub fn approach(cur: f32, target: f32, speed: f32, dt: f32) -> f32 {
    if cur == target || speed <= 0.0 {
        return target;
    }
    let k = 1.0 - (-speed * dt.max(0.0)).exp();
    cur + (target - cur) * saturate(k)
}

#[inline]
fn bezier_axis(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` evaluation using Newton-Raphson iteration.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let mut t = x;
    for _ in 0..8 {
        let cx = bezier_axis(t, x1, x2) - x;
        if cx.abs() < 1e-5 {
            break;
        }
        let u = 1.0 - t;
        let dx = 3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        if dx.abs() < 1e-6 {
            break;
        }
        t = saturate(t - cx / dx);
    }
    bezier_axis(t, y1, y2)
}

/// `cubic-bezier(.16, 1, .3, 1)` — panel & row entrance rise.
pub fn ease_rise(t: f32) -> f32 {
    cubic_bezier(0.16, 1.0, 0.30, 1.0, saturate(t))
}

/// `cubic-bezier(.34, 1.4, .64, 1)` — elastic pop / spring bounce.
pub fn ease_spring(t: f32) -> f32 {
    cubic_bezier(0.34, 1.40, 0.64, 1.0, saturate(t))
}

/// `cubic-bezier(.4, 0, .2, 1)` — smooth transition curve.
#[allow(dead_code)]
pub fn ease_out_quad(t: f32) -> f32 {
    cubic_bezier(0.40, 0.0, 0.20, 1.0, saturate(t))
}

/// Smooth 0.10s redirect transition for sliders and blur radius changes.
#[derive(Clone, Copy, Debug)]
pub struct SliderTransition {
    pub from: f32,
    pub target: f32,
    pub started: f64,
}

impl SliderTransition {
    pub const fn new(initial: f32) -> Self {
        Self {
            from: initial,
            target: initial,
            started: 0.0,
        }
    }

    pub fn sample(&mut self, value: f32, time: f64, animate: bool) -> f32 {
        const DURATION: f64 = 0.10;
        if !animate {
            self.from = value;
            self.target = value;
            return value;
        }
        let t = ((time - self.started) / DURATION).clamp(0.0, 1.0) as f32;
        let position = if t >= 1.0 {
            self.target
        } else {
            self.from + (self.target - self.from) * t
        };
        if (value - self.target).abs() > 1e-6 {
            self.from = position;
            self.target = value;
            self.started = time;
        }
        position
    }

    #[allow(dead_code)]
    pub fn snap(&mut self, value: f32) {
        self.from = value;
        self.target = value;
        self.started = 0.0;
    }
}

/// One-dimensional damped harmonic spring ported from Leibox `physics.ts`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring1D {
    pub x: f32,
    pub v: f32,
}

impl Spring1D {
    pub const fn new(initial: f32) -> Self {
        Self { x: initial, v: 0.0 }
    }

    #[allow(dead_code)]
    pub fn snap(&mut self, value: f32) {
        self.x = value;
        self.v = 0.0;
    }
}

/// Analytical damped spring step (`omega` = rad/s, `zeta` = damping ratio; 1.0 = critical).
/// Returns `true` while the spring is still moving.
pub fn step_spring(s: &mut Spring1D, target: f32, omega: f32, zeta: f32, dt: f32) -> bool {
    let dt = dt.clamp(0.0, 0.05);
    let d = s.x - target;
    if zeta > 0.9995 {
        let b = s.v + omega * d;
        let e = (-omega * dt).exp();
        s.x = target + (d + b * dt) * e;
        s.v = (s.v - omega * b * dt) * e;
    } else {
        let wd = omega * (1.0 - zeta * zeta).max(1e-6).sqrt();
        let b = (s.v + zeta * omega * d) / wd;
        let e = (-zeta * omega * dt).exp();
        let (sin, cos) = (wd * dt).sin_cos();
        let x = (d * cos + b * sin) * e;
        s.x = target + x;
        s.v = e * wd * (b * cos - d * sin) - zeta * omega * x;
    }
    let scale = 1.0_f32.max(target.abs());
    let settled = (s.x - target).abs() < 5e-4 * scale && s.v.abs() < 0.005 * scale;
    if settled {
        s.x = target;
        s.v = 0.0;
    }
    !settled
}

/// Rubber-band displacement: follows near 1:1 for short pulls and asymptotically approaches `limit`.
#[inline]
pub fn rubber_band(d: f32, limit: f32) -> f32 {
    if limit <= 1e-4 {
        return 0.0;
    }
    d.signum() * limit * (1.0 - 1.0 / (1.0 + d.abs() / limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_projection_round_trips_accurately() {
        let angle = 12.0_f32.to_radians();
        let (ux, uy) = (0.6_f32, 0.8_f32);
        let shorten = angle.cos() - 1.0;
        let depth = angle.sin() / (3.0 * 415.0);
        let proj = PanelProjection {
            xx: 1.0 + shorten * ux * ux,
            xy: shorten * ux * uy,
            yy: 1.0 + shorten * uy * uy,
            depth_x: depth * ux,
            depth_y: depth * uy,
        };
        for pt in [(0.0, 0.0), (180.0, -90.0), (-320.0, 210.0), (415.0, 280.0)] {
            let fwd = proj.forward(pt);
            let inv = proj.inverse(fwd);
            assert!((inv.0 - pt.0).abs() < 1e-3, "x mismatch: {pt:?} -> {fwd:?} -> {inv:?}");
            assert!((inv.1 - pt.1).abs() < 1e-3, "y mismatch: {pt:?} -> {fwd:?} -> {inv:?}");
        }
    }

    #[test]
    fn easing_curves_satisfy_endpoints_and_overshoot() {
        assert_eq!(ease_rise(0.0), 0.0);
        assert_eq!(ease_rise(1.0), 1.0);
        assert!(ease_rise(0.3) > 0.6);

        assert_eq!(ease_spring(0.0), 0.0);
        assert_eq!(ease_spring(1.0), 1.0);
        assert!(ease_spring(0.55) > 1.0, "ease_spring should overshoot slightly");

        assert_eq!(ease_out_quad(0.0), 0.0);
        assert_eq!(ease_out_quad(1.0), 1.0);
    }

    #[test]
    fn slider_transition_redirects_smoothly() {
        let mut tr = SliderTransition::new(10.0);
        assert_eq!(tr.sample(10.0, 0.0, true), 10.0);
        assert_eq!(tr.sample(20.0, 1.0, true), 10.0);
        let mid = tr.sample(20.0, 1.05, true);
        assert!((mid - 15.0).abs() < 0.05, "expected ~15, got {mid}");
        let redirected = tr.sample(0.0, 1.05, true);
        assert!((redirected - mid).abs() < 0.05);
        assert_eq!(tr.sample(0.0, 1.20, true), 0.0);
    }

    #[test]
    fn spring1d_press_overshoots_and_critical_converges() {
        let mut s = Spring1D::new(0.0);
        let mut max_x = 0.0_f32;
        for _ in 0..80 {
            step_spring(&mut s, 1.0, 16.0, 0.6, 1.0 / 60.0);
            max_x = max_x.max(s.x);
        }
        assert!(max_x > 1.04, "underdamped press spring should overshoot: max_x={max_x}");
        assert!((s.x - 1.0).abs() < 1e-2);

        let mut sc = Spring1D::new(0.0);
        let mut max_c = 0.0_f32;
        for _ in 0..80 {
            step_spring(&mut sc, 1.0, 30.0, 1.0, 1.0 / 60.0);
            max_c = max_c.max(sc.x);
        }
        assert!(max_c <= 1.002, "critically damped spring must not overshoot: max_c={max_c}");
        assert!((sc.x - 1.0).abs() < 1e-3);

        assert!(rubber_band(1000.0, 6.0) < 6.0);
        assert!(rubber_band(-1000.0, 6.0) > -6.0);
    }
}
