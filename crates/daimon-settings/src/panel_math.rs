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

/// Velocity-stretching liquid droplet tab indicator spring with fading specular comet trail.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct LiquidTabSpring {
    pub x: Spring1D,
    pub w: Spring1D,
    pub trail_x: f32,
    pub trail_alpha: f32,
    pub ready: bool,
}

#[allow(dead_code)]
impl LiquidTabSpring {
    pub const fn new() -> Self {
        Self {
            x: Spring1D::new(0.0),
            w: Spring1D::new(0.0),
            trail_x: 0.0,
            trail_alpha: 0.0,
            ready: false,
        }
    }

    pub fn step(
        &mut self,
        target_x: f32,
        target_w: f32,
        dt: f32,
        animate: bool,
    ) -> (f32, f32, f32, f32, bool) {
        if !self.ready || !animate {
            self.x.snap(target_x);
            self.w.snap(target_w);
            self.trail_x = target_x;
            self.trail_alpha = 0.0;
            self.ready = true;
            return (target_x, target_w, target_x, 0.0, false);
        }
        let mx = step_spring(&mut self.x, target_x, 20.0, 0.72, dt);
        let mw = step_spring(&mut self.w, target_w, 20.0, 0.72, dt);
        let stretch = (self.x.v.abs() * 0.042).min(target_w * 0.48);
        let (render_x, render_w) = if self.x.v > 0.0 {
            (self.x.x - stretch * 0.35, self.w.x + stretch)
        } else {
            (self.x.x - stretch * 0.65, self.w.x + stretch)
        };
        self.trail_x = approach(self.trail_x, self.x.x, 9.0, dt);
        self.trail_alpha = ((self.x.x - self.trail_x).abs() / 48.0).clamp(0.0, 1.0);
        let moving = mx || mw || self.trail_alpha > 0.01 || stretch > 0.25;
        (
            render_x,
            render_w.max(1.0),
            self.trail_x,
            self.trail_alpha,
            moving,
        )
    }
}

impl Default for LiquidTabSpring {
    fn default() -> Self {
        Self::new()
    }
}

/// Single ambient optical dust/light mote with gentle orbital drift and cursor repulsion.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct AmbientMote {
    pub anchor_u: f32,
    pub anchor_v: f32,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub phase: f32,
    pub orbit_r: f32,
    pub orbit_spd: f32,
    pub alpha_base: f32,
}

/// Fixed-capacity stack-allocated field of 28 ambient motes (zero heap allocation).
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct AmbientMoteField {
    pub motes: [AmbientMote; 28],
    pub time: f32,
}

#[allow(dead_code)]
impl AmbientMoteField {
    pub fn new() -> Self {
        let mut seed: u32 = 0x5EED_DA10;
        let mut next_f32 = || -> f32 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32) / ((1u32 << 24) as f32)
        };

        let mut motes = [AmbientMote {
            anchor_u: 0.5,
            anchor_v: 0.5,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            radius: 1.5,
            phase: 0.0,
            orbit_r: 0.02,
            orbit_spd: 0.5,
            alpha_base: 0.3,
        }; 28];

        for m in &mut motes {
            m.anchor_u = 0.06 + next_f32() * 0.88;
            m.anchor_v = 0.08 + next_f32() * 0.84;
            m.radius = 1.0 + next_f32() * 1.8;
            m.phase = next_f32() * std::f32::consts::TAU;
            m.orbit_r = 0.012 + next_f32() * 0.033;
            m.orbit_spd = 0.25 + next_f32() * 0.60;
            m.alpha_base = 0.16 + next_f32() * 0.39;
        }

        Self { motes, time: 0.0 }
    }

    pub fn step(&mut self, dt: f32, bounds: RectF, cursor: (f32, f32), cursor_vel: (f32, f32)) {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;
        let orbit_scale = bounds.h.min(bounds.w).max(60.0);
        let min_x = bounds.x + 2.0;
        let max_x = (bounds.x + bounds.w - 2.0).max(min_x);
        let min_y = bounds.y + 2.0;
        let max_y = (bounds.y + bounds.h - 2.0).max(min_y);
        let damp = (-4.8 * dt).exp();

        for m in &mut self.motes {
            let ang = self.time * m.orbit_spd + m.phase;
            let r_px = m.orbit_r * orbit_scale;
            let tx = bounds.x + m.anchor_u * bounds.w + ang.cos() * r_px;
            let ty = bounds.y + m.anchor_v * bounds.h + (ang * 0.83 + m.phase * 0.5).sin() * r_px;

            if m.x == 0.0 && m.y == 0.0 {
                m.x = tx.clamp(min_x, max_x);
                m.y = ty.clamp(min_y, max_y);
            }

            let dx = m.x - cursor.0;
            let dy = m.y - cursor.1;
            let dist = dx.hypot(dy);
            if dist < 110.0 {
                let w = saturate(1.0 - dist / 110.0);
                let w2 = w * w;
                let (nx, ny) = if dist > 1e-3 {
                    (dx / dist, dy / dist)
                } else {
                    (m.phase.cos(), m.phase.sin())
                };
                let repel = 420.0 * w2;
                m.vx += (nx * repel + cursor_vel.0 * 0.12 * w2) * dt;
                m.vy += (ny * repel + cursor_vel.1 * 0.12 * w2) * dt;
            }

            m.vx += (tx - m.x) * 14.0 * dt;
            m.vy += (ty - m.y) * 14.0 * dt;
            m.vx *= damp;
            m.vy *= damp;
            m.x = (m.x + m.vx * dt).clamp(min_x, max_x);
            m.y = (m.y + m.vy * dt).clamp(min_y, max_y);
        }
    }
}

impl Default for AmbientMoteField {
    fn default() -> Self {
        Self::new()
    }
}

/// Interactive candidate preview showcase state with auto-cycling and hover lock.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct PreviewShowcase {
    pub selected_idx: usize,
    pub active_pos: Spring1D,
    pub caret_phase: f32,
    pub star_angle: f32,
    pub auto_timer: f32,
}

#[allow(dead_code)]
impl PreviewShowcase {
    pub const fn new() -> Self {
        Self {
            selected_idx: 0,
            active_pos: Spring1D::new(0.0),
            caret_phase: 0.0,
            star_angle: 0.0,
            auto_timer: 0.0,
        }
    }

    pub fn step(&mut self, dt: f32, hover_idx: Option<usize>, animate: bool) {
        if !animate {
            if let Some(idx) = hover_idx {
                self.selected_idx = idx.min(3);
            }
            self.active_pos.snap(self.selected_idx as f32);
            return;
        }
        let dt = dt.clamp(0.0, 0.05);
        self.caret_phase = (self.caret_phase + dt * 3.1) % std::f32::consts::TAU;
        self.star_angle = (self.star_angle + dt * 1.15) % std::f32::consts::TAU;
        if let Some(idx) = hover_idx {
            self.selected_idx = idx.min(3);
            self.auto_timer = 0.0;
        } else {
            self.auto_timer += dt;
            if self.auto_timer >= 1.85 {
                self.auto_timer = 0.0;
                self.selected_idx = (self.selected_idx + 1) % 4;
            }
        }
        step_spring(&mut self.active_pos, self.selected_idx as f32, 18.0, 0.74, dt);
    }
}

impl Default for PreviewShowcase {
    fn default() -> Self {
        Self::new()
    }
}

/// Directional horizontal parallax entrance spring for section switches.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct SectionParallax {
    pub offset: Spring1D,
}

#[allow(dead_code)]
impl SectionParallax {
    pub const fn new() -> Self {
        Self {
            offset: Spring1D::new(0.0),
        }
    }

    pub fn trigger(&mut self, dir: f32) {
        self.offset.x = if dir >= 0.0 { 34.0 } else { -34.0 };
        self.offset.v = 0.0;
    }

    pub fn step(&mut self, dt: f32, animate: bool) -> (f32, bool) {
        if !animate {
            self.offset.snap(0.0);
            return (0.0, false);
        }
        let moving = step_spring(&mut self.offset, 0.0, 22.0, 0.86, dt);
        (self.offset.x, moving)
    }
}

impl Default for SectionParallax {
    fn default() -> Self {
        Self::new()
    }
}

/// Single tangential spark emitted during Astrolabe ignition, click pulse, or syzygy.
#[derive(Clone, Copy, Debug, Default)]
pub struct OrbitalSpark {
    pub active: bool,
    pub angle: f32,
    pub radius: f32,
    pub v_angle: f32,
    pub v_radius: f32,
    pub age: f32,
    pub life: f32,
    pub size: f32,
}

/// Single 3D-tilted orbital ring inside the celestial armillary ("astrolabe").
#[derive(Clone, Copy, Debug)]
pub struct AstrolabeOrbit {
    pub radius: f32,
    pub pitch: f32,
    pub roll: f32,
    pub yaw: f32,
    pub yaw_speed: f32,
    pub sat_angle: f32,
    pub sat_speed: f32,
    pub sat2_offset: f32,
    pub is_gold: bool,
}

impl AstrolabeOrbit {
    /// Projects a point at angle `theta` along this tilted 3D ring into screen space
    /// `(px, py, z_norm)` relative to the dial center. `z_norm < 0` lies behind the
    /// eclipse core; `z_norm >= 0` wraps in front of it.
    pub fn project_point(
        &self,
        theta: f32,
        gimbal_x: f32,
        gimbal_y: f32,
        unfold: f32,
        base_r: f32,
    ) -> (f32, f32, f32) {
        let r = base_r * self.radius;
        let x0 = r * theta.cos();
        let y0 = r * theta.sin();

        // 1. Yaw rotation around local Z
        let (sy, cy) = self.yaw.sin_cos();
        let x1 = x0 * cy - y0 * sy;
        let y1 = x0 * sy + y0 * cy;

        // 2. Pitch rotation around X (modulated by unfold & cursor gimbal)
        let eff_pitch = self.pitch * unfold + gimbal_y * 0.42;
        let (sp, cp) = eff_pitch.sin_cos();
        let x2 = x1;
        let y2 = y1 * cp;
        let z2 = y1 * sp;

        // 3. Roll rotation around Z (modulated by cursor gimbal)
        let eff_roll = self.roll + gimbal_x * 0.36;
        let (sr, cr) = eff_roll.sin_cos();
        let x3 = x2 * cr - y2 * sr;
        let y3 = x2 * sr + y2 * cr;
        let z3 = z2;

        let safe_r = base_r.max(1.0);
        let denom = (1.0 - z3 / (safe_r * 5.2)).max(0.45);
        let persp = 1.0 / denom;
        (x3 * persp, y3 * persp, z3 / safe_r)
    }
}

/// Zero-allocation 3D celestial armillary kinematics, ignition sequence, cursor
/// magnetic gimbal, pulse shockwaves, spark pool, and syzygy alignment detector.
#[derive(Clone, Debug)]
pub struct AstrolabeRig {
    pub orbits: [AstrolabeOrbit; 3],
    pub ignition: f32,
    pub ring_reveal: Spring1D,
    pub gimbal_x: Spring1D,
    pub gimbal_y: Spring1D,
    pub hover_energy: f32,
    pub spin_boost: Spring1D,
    pub pulse_rings: [f32; 3],
    pub sparks: [OrbitalSpark; 16],
    pub outer_vernier_angle: f32,
    pub inner_corona_angle: f32,
    pub syzygy_cooldown: f32,
    rng_state: u32,
}

impl AstrolabeRig {
    pub fn new() -> Self {
        let orbits = [
            AstrolabeOrbit {
                radius: 1.18,
                pitch: 0.84,
                roll: -0.44,
                yaw: 0.2,
                yaw_speed: 0.26,
                sat_angle: 0.4,
                sat_speed: 0.94,
                sat2_offset: 3.14,
                is_gold: true,
            },
            AstrolabeOrbit {
                radius: 1.12,
                pitch: -0.90,
                roll: 0.68,
                yaw: 1.9,
                yaw_speed: -0.38,
                sat_angle: 2.3,
                sat_speed: -1.20,
                sat2_offset: 2.85,
                is_gold: false,
            },
            AstrolabeOrbit {
                radius: 1.04,
                pitch: 0.96,
                roll: 1.96,
                yaw: 4.1,
                yaw_speed: 0.52,
                sat_angle: 4.8,
                sat_speed: 1.52,
                sat2_offset: 3.14,
                is_gold: false,
            },
        ];
        let mut rig = Self {
            orbits,
            ignition: 0.0,
            ring_reveal: Spring1D::new(0.0),
            gimbal_x: Spring1D::new(0.0),
            gimbal_y: Spring1D::new(0.0),
            hover_energy: 0.0,
            spin_boost: Spring1D::new(1.5),
            pulse_rings: [0.0, -1.0, -1.0],
            sparks: [OrbitalSpark::default(); 16],
            outer_vernier_angle: 0.0,
            inner_corona_angle: 0.0,
            syzygy_cooldown: 2.4,
            rng_state: 0xA57B_01AB,
        };
        rig.emit_sparks(8, 0.72, 1.35);
        rig
    }

    fn next_f32(&mut self) -> f32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        ((self.rng_state >> 8) as f32) / ((1u32 << 24) as f32)
    }

    fn fire_pulse_ring(&mut self) {
        if let Some(slot) = self.pulse_rings.iter_mut().find(|v| **v < 0.0) {
            *slot = 0.0;
            return;
        }
        // Overwrite the oldest (largest progress) ring slot.
        let mut oldest_idx = 0;
        let mut max_v = self.pulse_rings[0];
        for (i, &v) in self.pulse_rings.iter().enumerate().skip(1) {
            if v > max_v {
                max_v = v;
                oldest_idx = i;
            }
        }
        self.pulse_rings[oldest_idx] = 0.0;
    }

    fn emit_sparks(&mut self, count: usize, min_r: f32, max_vr: f32) {
        let tau = std::f32::consts::TAU;
        let mut spawned = 0;
        for i in 0..self.sparks.len() {
            if spawned >= count {
                break;
            }
            if !self.sparks[i].active {
                let ang = self.next_f32() * tau;
                let dir = if self.next_f32() >= 0.5 { 1.0 } else { -1.0 };
                let r = min_r + self.next_f32() * 0.28;
                let v_ang = dir * (1.2 + self.next_f32() * 2.2);
                let v_rad = 0.42 + self.next_f32() * (max_vr - 0.42).max(0.2);
                let life = 0.52 + self.next_f32() * 0.48;
                let size = 1.2 + self.next_f32() * 1.4;
                self.sparks[i] = OrbitalSpark {
                    active: true,
                    angle: ang,
                    radius: r,
                    v_angle: v_ang,
                    v_radius: v_rad,
                    age: 0.0,
                    life,
                    size,
                };
                spawned += 1;
            }
        }
        // If pool was full, recycle slots from the start so click pulses always pop.
        let mut idx = 0;
        while spawned < count && idx < self.sparks.len() {
            let ang = self.next_f32() * tau;
            let dir = if self.next_f32() >= 0.5 { 1.0 } else { -1.0 };
            let r = min_r + self.next_f32() * 0.28;
            let v_ang = dir * (1.4 + self.next_f32() * 2.4);
            let v_rad = 0.45 + self.next_f32() * (max_vr - 0.45).max(0.2);
            let life = 0.52 + self.next_f32() * 0.44;
            let size = 1.25 + self.next_f32() * 1.45;
            self.sparks[idx] = OrbitalSpark {
                active: true,
                angle: ang,
                radius: r,
                v_angle: v_ang,
                v_radius: v_rad,
                age: 0.0,
                life,
                size,
            };
            spawned += 1;
            idx += 1;
        }
    }

    pub fn trigger_ignition(&mut self) {
        self.ignition = 0.0;
        self.ring_reveal.snap(0.0);
        self.fire_pulse_ring();
        self.spin_boost.x = 1.6;
        self.emit_sparks(8, 0.72, 1.35);
    }

    pub fn trigger_pulse(&mut self) {
        self.fire_pulse_ring();
        self.spin_boost.x = (self.spin_boost.x + 2.6).min(4.8);
        self.emit_sparks(12, 0.66, 1.72);
    }

    pub fn step(
        &mut self,
        dt: f32,
        dial_center: (f32, f32),
        dial_r: f32,
        cursor: (f32, f32),
        cursor_valid: bool,
        animate: bool,
    ) {
        if !animate {
            self.ignition = 1.0;
            self.ring_reveal.snap(1.0);
            self.gimbal_x.snap(0.0);
            self.gimbal_y.snap(0.0);
            self.spin_boost.snap(0.0);
            self.hover_energy = 0.0;
            self.pulse_rings = [-1.0; 3];
            for sp in &mut self.sparks {
                sp.active = false;
            }
            return;
        }

        let dt = dt.clamp(0.0, 0.05);
        let tau = std::f32::consts::TAU;
        self.ignition = (self.ignition + dt / 1.35).min(1.0);
        step_spring(&mut self.ring_reveal, 1.0, 9.5, 0.68, dt);

        // Cursor magnetic gimbal tilt
        let (tx, ty, target_hover) = if cursor_valid {
            let dx = cursor.0 - dial_center.0;
            let dy = cursor.1 - dial_center.1;
            let dist = dx.hypot(dy);
            let reach = (dial_r * 2.4).max(40.0);
            let prox = saturate(1.0 - dist / reach);
            let gx = (dx / reach).clamp(-1.0, 1.0) * prox;
            let gy = (dy / reach).clamp(-1.0, 1.0) * prox;
            let hv = if dist < dial_r * 1.45 { 1.0 } else { 0.0 };
            (gx, gy, hv)
        } else {
            (0.0, 0.0, 0.0)
        };
        step_spring(&mut self.gimbal_x, tx, 12.0, 0.72, dt);
        step_spring(&mut self.gimbal_y, ty, 12.0, 0.72, dt);
        self.hover_energy = approach(self.hover_energy, target_hover, 9.0, dt);

        step_spring(&mut self.spin_boost, 0.0, 4.2, 0.85, dt);
        let spd = 1.0 + 0.42 * self.hover_energy + self.spin_boost.x.max(0.0);

        self.outer_vernier_angle = (self.outer_vernier_angle - 0.11 * spd * dt).rem_euclid(tau);
        self.inner_corona_angle = (self.inner_corona_angle + 0.28 * spd * dt).rem_euclid(tau);
        for orb in &mut self.orbits {
            orb.yaw = (orb.yaw + orb.yaw_speed * spd * dt).rem_euclid(tau);
            orb.sat_angle = (orb.sat_angle + orb.sat_speed * spd * dt).rem_euclid(tau);
        }

        for pr in &mut self.pulse_rings {
            if *pr >= 0.0 {
                *pr += dt / 1.05;
                if *pr > 1.0 {
                    *pr = -1.0;
                }
            }
        }

        let rad_damp = (-2.6 * dt).exp();
        for sp in &mut self.sparks {
            if sp.active {
                sp.age += dt;
                if sp.age >= sp.life {
                    sp.active = false;
                } else {
                    sp.angle = (sp.angle + sp.v_angle * dt).rem_euclid(tau);
                    sp.radius += sp.v_radius * dt;
                    sp.v_radius *= rad_damp;
                }
            }
        }

        // Automatic syzygy detection when Orbit 0 and Orbit 1 primary satellites align
        if self.ignition >= 0.99 {
            self.syzygy_cooldown = (self.syzygy_cooldown - dt).max(0.0);
            if self.syzygy_cooldown <= 0.0 {
                let p0 = self.orbits[0].project_point(
                    self.orbits[0].sat_angle,
                    self.gimbal_x.x,
                    self.gimbal_y.x,
                    1.0,
                    dial_r.max(1.0),
                );
                let p1 = self.orbits[1].project_point(
                    self.orbits[1].sat_angle,
                    self.gimbal_x.x,
                    self.gimbal_y.x,
                    1.0,
                    dial_r.max(1.0),
                );
                let a0 = p0.1.atan2(p0.0);
                let a1 = p1.1.atan2(p1.0);
                let mut diff = (a0 - a1).abs().rem_euclid(tau);
                if diff > std::f32::consts::PI {
                    diff = tau - diff;
                }
                if diff < 0.14 {
                    self.fire_pulse_ring();
                    self.spin_boost.x = (self.spin_boost.x + 0.75).min(4.8);
                    self.emit_sparks(5, 0.74, 1.25);
                    self.syzygy_cooldown = 7.5;
                }
            }
        }
    }
}

impl Default for AstrolabeRig {
    fn default() -> Self {
        Self::new()
    }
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

    #[test]
    fn liquid_tab_spring_stretches_and_converges() {
        let mut tab = LiquidTabSpring::new();
        let (x0, w0, tx0, ta0, mv0) = tab.step(20.0, 80.0, 1.0 / 60.0, true);
        assert_eq!((x0, w0, tx0, ta0, mv0), (20.0, 80.0, 20.0, 0.0, false));

        let mut max_w = 80.0_f32;
        let mut saw_trail = false;
        let mut last = (0.0, 0.0, 0.0, 0.0, true);
        for _ in 0..160 {
            last = tab.step(260.0, 92.0, 1.0 / 60.0, true);
            max_w = max_w.max(last.1);
            if last.3 > 0.15 {
                saw_trail = true;
            }
        }
        assert!(max_w > 96.0, "expected velocity-driven stretch, max_w={max_w}");
        assert!(saw_trail, "expected specular comet trail alpha > 0.15 during motion");
        assert!((last.0 - 260.0).abs() < 0.5, "x did not converge: {}", last.0);
        assert!((last.1 - 92.0).abs() < 0.5, "w did not converge: {}", last.1);
        assert!(!last.4, "expected spring and trail to settle");
    }

    #[test]
    fn ambient_mote_field_repels_cursor_and_stays_bounded() {
        let bounds = RectF::new(10.0, 20.0, 400.0, 300.0);
        let mut field = AmbientMoteField::new();
        field.step(1.0 / 60.0, bounds, (-500.0, -500.0), (0.0, 0.0));
        let target_pt = (field.motes[0].x, field.motes[0].y);

        // Place cursor right on mote 0 with strong velocity and step several frames.
        for _ in 0..20 {
            field.step(1.0 / 60.0, bounds, target_pt, (220.0, -140.0));
        }
        let dist_after = (field.motes[0].x - target_pt.0).hypot(field.motes[0].y - target_pt.1);
        assert!(dist_after > 1.0, "expected mote repulsion away from cursor, dist={dist_after}");

        for m in &field.motes {
            assert!(m.x >= bounds.x && m.x <= bounds.x + bounds.w, "mote x out of bounds: {}", m.x);
            assert!(m.y >= bounds.y && m.y <= bounds.y + bounds.h, "mote y out of bounds: {}", m.y);
            assert!((1.0..=2.8).contains(&m.radius));
            assert!((0.012..=0.045).contains(&m.orbit_r));
            assert!((0.25..=0.85).contains(&m.orbit_spd));
            assert!((0.16..=0.55).contains(&m.alpha_base));
        }
    }

    #[test]
    fn preview_showcase_cycles_and_locks_on_hover() {
        let mut sc = PreviewShowcase::new();
        assert_eq!(sc.selected_idx, 0);
        // Step 2.0 seconds total without hover -> should cycle to 1.
        for _ in 0..120 {
            sc.step(1.0 / 60.0, None, true);
        }
        assert_eq!(sc.selected_idx, 1);
        assert!(sc.active_pos.x > 0.2);

        // Hover index 3 locks selection and resets auto_timer.
        for _ in 0..90 {
            sc.step(1.0 / 60.0, Some(3), true);
        }
        assert_eq!(sc.selected_idx, 3);
        assert_eq!(sc.auto_timer, 0.0);
        assert!((sc.active_pos.x - 3.0).abs() < 0.05);

        // Reduced motion snaps immediately.
        sc.step(1.0 / 60.0, Some(2), false);
        assert_eq!(sc.selected_idx, 2);
        assert_eq!(sc.active_pos.x, 2.0);
    }

    #[test]
    fn section_parallax_triggers_direction_and_settles() {
        let mut p = SectionParallax::new();
        p.trigger(1.0);
        assert_eq!(p.offset.x, 34.0);
        let (x_mid, moving_mid) = p.step(1.0 / 60.0, true);
        assert!(moving_mid);
        assert!(x_mid > 0.0 && x_mid < 34.0);

        let mut last = (x_mid, moving_mid);
        for _ in 0..120 {
            last = p.step(1.0 / 60.0, true);
        }
        assert!((last.0).abs() < 1e-2);
        assert!(!last.1);

        p.trigger(-1.0);
        assert_eq!(p.offset.x, -34.0);
        let (snapped, moving_off) = p.step(1.0 / 60.0, false);
        assert_eq!((snapped, moving_off), (0.0, false));
    }

    #[test]
    fn astrolabe_rig_ignition_gimbal_pulse_and_reduce_motion() {
        let mut rig = AstrolabeRig::new();
        assert_eq!(rig.ignition, 0.0);
        assert!(rig.pulse_rings[0] >= 0.0, "opening should launch an ignition pulse ring");
        assert!(rig.sparks.iter().any(|sp| sp.active), "opening should emit sparks");

        // Projection produces finite coordinates spanning both front (z >= 0) and back (z < 0) hemispheres.
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for i in 0..32 {
            let th = std::f32::consts::TAU * (i as f32 / 32.0);
            let (px, py, pz) = rig.orbits[0].project_point(th, 0.1, -0.1, 1.0, 66.0);
            assert!(px.is_finite() && py.is_finite() && pz.is_finite());
            min_z = min_z.min(pz);
            max_z = max_z.max(pz);
        }
        assert!(min_z < -0.2 && max_z > 0.2, "orbit must span both hemispheres: {min_z}..{max_z}");

        // Ignition ramps from 0.0 to 1.0 over ~1.35s.
        rig.step(0.016, (100.0, 100.0), 66.0, (125.0, 82.0), true, true);
        let ign_early = rig.ignition;
        assert!(ign_early > 0.0 && ign_early < 1.0);
        for _ in 0..100 {
            rig.step(0.02, (100.0, 100.0), 66.0, (132.0, 74.0), true, true);
        }
        assert!((rig.ignition - 1.0).abs() < 1e-4, "ignition should settle at 1.0: {}", rig.ignition);
        assert!(rig.gimbal_x.x.abs() > 0.02 && rig.gimbal_y.x.abs() > 0.02, "cursor should tilt gimbal");
        assert!(rig.hover_energy > 0.5, "cursor near dial should raise hover_energy: {}", rig.hover_energy);

        // Click pulse launches a shockwave, emits sparks, and boosts spin momentum that decays.
        let boost_before = rig.spin_boost.x;
        rig.trigger_pulse();
        let boost_peak = rig.spin_boost.x;
        assert!(boost_peak > boost_before + 1.5);
        assert!(rig.pulse_rings.iter().any(|&v| v == 0.0));
        assert!(rig.sparks.iter().filter(|sp| sp.active).count() >= 12);
        for _ in 0..80 {
            rig.step(0.02, (100.0, 100.0), 66.0, (0.0, 0.0), false, true);
        }
        assert!(rig.spin_boost.x < boost_peak * 0.25, "spin_boost should decay: {}", rig.spin_boost.x);

        // Reduced motion locks static pose with zero active sparks/pulses.
        rig.step(0.016, (100.0, 100.0), 66.0, (130.0, 80.0), true, false);
        assert_eq!(rig.ignition, 1.0);
        assert_eq!(rig.ring_reveal.x, 1.0);
        assert_eq!(rig.gimbal_x.x, 0.0);
        assert_eq!(rig.gimbal_y.x, 0.0);
        assert_eq!(rig.spin_boost.x, 0.0);
        assert_eq!(rig.hover_energy, 0.0);
        assert!(rig.pulse_rings.iter().all(|&v| v < 0.0));
        assert!(rig.sparks.iter().all(|sp| !sp.active));
    }
}
