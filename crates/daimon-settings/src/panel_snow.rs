// SPDX-License-Identifier: Apache-2.0
//! Ambient drifting snow particle layer inside the glass panel, ported 1:1
//! from PanelUI (`snow.cpp`).

use crate::panel_theme::with_alpha;
use std::f32::consts::TAU;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::{ID2D1DeviceContext, D2D1_ELLIPSE};

#[derive(Clone, Copy)]
struct Flake {
    x: f32,
    y: f32,
    r: f32,
    speed: f32,
    alpha: f32,
    phase: f32,
    sway: f32,
}

#[inline]
fn rand01(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*state >> 8) & 0xFFFF) as f32 / 65535.0
}

pub struct Snow {
    flakes: Vec<Flake>,
    w: f32,
    h: f32,
    density: f32,
    rng: u32,
}

impl Default for Snow {
    fn default() -> Self {
        Self::new()
    }
}

impl Snow {
    pub fn new() -> Self {
        Self {
            flakes: Vec::new(),
            w: 1.0,
            h: 1.0,
            density: 45.0,
            rng: 0x9E37_79B9,
        }
    }

    fn make(&mut self, spread: bool) -> Flake {
        Flake {
            x: rand01(&mut self.rng) * self.w,
            y: if spread {
                rand01(&mut self.rng) * self.h
            } else {
                -12.0
            },
            r: 0.6 + rand01(&mut self.rng) * 1.8,
            speed: 7.0 + rand01(&mut self.rng) * 16.0,
            alpha: 0.16 + rand01(&mut self.rng) * 0.42,
            phase: rand01(&mut self.rng) * TAU,
            sway: 0.25 + rand01(&mut self.rng) * 0.85,
        }
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        if (w - self.w).abs() < 0.5 && (h - self.h).abs() < 0.5 {
            return;
        }
        let old_w = self.w;
        let old_h = self.h;
        self.w = w.max(1.0);
        self.h = h.max(1.0);
        for f in &mut self.flakes {
            f.x *= self.w / old_w;
            f.y *= self.h / old_h;
        }
        self.update_count();
    }

    pub fn set_density(&mut self, density: f32) {
        if (density - self.density).abs() < 0.5 {
            return;
        }
        self.density = density;
        self.update_count();
    }

    fn update_count(&mut self) {
        let target = (((self.w * self.h) / 5200.0) * (self.density / 100.0) + 0.5) as i32;
        let target = target.clamp(0, 260) as usize;
        if self.flakes.len() > target {
            self.flakes.truncate(target);
        }
        while self.flakes.len() < target {
            let flake = self.make(true);
            self.flakes.push(flake);
        }
    }

    pub fn update(&mut self, dt: f32, speed: f32, paused: bool) {
        if paused || dt <= 0.0 {
            return;
        }
        let factor = speed / 18.0;
        let w = self.w;
        let h = self.h;
        for i in 0..self.flakes.len() {
            let f = &mut self.flakes[i];
            f.phase += dt * 0.7;
            f.y += f.speed * factor * dt;
            f.x += f.phase.sin() * f.sway * 16.0 * dt;
            if f.y > h + 12.0 || f.x < -16.0 || f.x > w + 16.0 {
                self.flakes[i] = self.make(false);
            }
        }
    }

    pub fn draw(
        &self,
        ctx: &ID2D1DeviceContext,
        origin: (f32, f32),
        radius: f32,
        base_color: D2D1_COLOR_F,
    ) {
        if self.flakes.is_empty() || base_color.a <= 0.002 {
            return;
        }
        let Ok(brush) = (unsafe { ctx.CreateSolidColorBrush(&base_color, None) }) else {
            return;
        };
        let base_a = base_color.a;
        let r2 = radius * radius;
        for f in &self.flakes {
            let px = origin.0 + f.x;
            let py = origin.1 + f.y;
            if radius > 0.0 {
                let cx = px.clamp(origin.0 + radius, (origin.0 + self.w - radius).max(origin.0 + radius));
                let cy = py.clamp(origin.1 + radius, (origin.1 + self.h - radius).max(origin.1 + radius));
                let dx = px - cx;
                let dy = py - cy;
                if dx * dx + dy * dy > r2 {
                    continue;
                }
            }
            let c = with_alpha(base_color, f.alpha * base_a);
            unsafe {
                brush.SetColor(&c);
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: px, y: py },
                        radiusX: f.r,
                        radiusY: f.r,
                    },
                    &brush,
                );
            }
        }
    }
}
