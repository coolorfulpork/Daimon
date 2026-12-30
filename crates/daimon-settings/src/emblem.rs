// SPDX-License-Identifier: Apache-2.0
//! Shared native Direct2D heraldic vector sigil for Daimon IME ("Daimon Eclipse").
//!
//! Renders the sacred-demonic twin-blade emblem in five geometric strata:
//! 1. Radial eclipse aura (crimson center -> amber halo -> transparent)
//! 2. Outer divine astrolabe double ring with cardinal star-spikes & diagonal studs
//! 3. Twin tapered crescent blades (demonic crimson left, guardian gold right)
//! 4. Sacred diamond sanctuary frame with apex accents
//! 5. Faceted split crimson/gold prism eye with slit pupil and 4-point starburst flare

use std::f32::consts::PI;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1RadialGradientBrush, ID2D1SolidColorBrush, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
};

const fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
fn scale_a(c: D2D1_COLOR_F, factor: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: (c.a * factor).clamp(0.0, 1.0),
        ..c
    }
}

/// Parameters controlling pose, animation phase, and aura visibility for the Daimon sigil.
#[derive(Debug, Clone, Copy)]
pub struct SigilStyle {
    pub radius: f32,
    pub alpha: f32,
    pub ring_rot_rad: f32,
    pub blade_rot_rad: f32,
    pub blade_spread: f32,
    pub eye_open: f32,
    pub ring_scale: f32,
    pub show_aura: bool,
}

impl SigilStyle {
    pub const fn static_emblem(radius: f32) -> Self {
        Self {
            radius,
            alpha: 1.0,
            ring_rot_rad: 0.0,
            blade_rot_rad: 0.0,
            blade_spread: 0.0,
            eye_open: 1.0,
            ring_scale: 1.0,
            show_aura: true,
        }
    }

    pub const fn watermark(radius: f32, alpha: f32) -> Self {
        Self {
            radius,
            alpha,
            ring_rot_rad: 0.0,
            blade_rot_rad: 0.0,
            blade_spread: 0.0,
            eye_open: 1.0,
            ring_scale: 1.0,
            show_aura: false,
        }
    }
}

fn make_linear_v(
    rt: &ID2D1HwndRenderTarget,
    y0: f32,
    y1: f32,
    c0: D2D1_COLOR_F,
    c1: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
        D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
    ];
    unsafe {
        let col = rt
            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
            endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
        };
        rt.CreateLinearGradientBrush(&props, None, &col).ok()
    }
}

pub fn make_radial_aura(
    rt: &ID2D1HwndRenderTarget,
    center: D2D_POINT_2F,
    radius: f32,
    stops: &[D2D1_GRADIENT_STOP],
) -> Option<ID2D1RadialGradientBrush> {
    unsafe {
        let col = rt
            .CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()?;
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center,
            gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
            radiusX: radius.max(1.0),
            radiusY: radius.max(1.0),
        };
        rt.CreateRadialGradientBrush(&props, None, &col).ok()
    }
}

fn fill_polygon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    pts: &[D2D_POINT_2F],
    brush: &ID2D1Brush,
) {
    if pts.len() < 3 {
        return;
    }
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, brush, None);
    }
}

fn stroke_polygon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    pts: &[D2D_POINT_2F],
    brush: &ID2D1SolidColorBrush,
    width: f32,
) {
    if pts.len() < 3 {
        return;
    }
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.DrawGeometry(&geom, brush, width, None);
    }
}

pub fn fill_diamond(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let pts = [
        D2D_POINT_2F { x: cx, y: cy - ry },
        D2D_POINT_2F { x: cx + rx, y: cy },
        D2D_POINT_2F { x: cx, y: cy + ry },
        D2D_POINT_2F { x: cx - rx, y: cy },
    ];
    let br: ID2D1Brush = match windows::core::Interface::cast(brush) {
        Ok(b) => b,
        Err(_) => return,
    };
    fill_polygon(factory, rt, &pts, &br);
}

fn fill_tapered_crescent(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    center: D2D_POINT_2F,
    r_outer: f32,
    max_thick: f32,
    start_ang: f32,
    sweep_ang: f32,
    fill_brush: &ID2D1Brush,
    edge_brush: Option<&ID2D1SolidColorBrush>,
    edge_w: f32,
) {
    const SAMPLES: usize = 28;
    let mut pts = Vec::with_capacity((SAMPLES + 1) * 2);
    for i in 0..=SAMPLES {
        let t = i as f32 / SAMPLES as f32;
        let ang = start_ang + sweep_ang * t;
        pts.push(D2D_POINT_2F {
            x: center.x + r_outer * ang.cos(),
            y: center.y + r_outer * ang.sin(),
        });
    }
    for i in (0..=SAMPLES).rev() {
        let t = i as f32 / SAMPLES as f32;
        let ang = start_ang + sweep_ang * t;
        let profile = (t * PI).sin().powf(0.88);
        let r_in = (r_outer - max_thick * profile).max(2.0);
        pts.push(D2D_POINT_2F {
            x: center.x + r_in * ang.cos(),
            y: center.y + r_in * ang.sin(),
        });
    }
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, fill_brush, None);
        if let Some(eb) = edge_brush {
            rt.DrawGeometry(&geom, eb, edge_w, None);
        }
    }
}

fn fill_four_point_star(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    center: D2D_POINT_2F,
    arm_h: f32,
    arm_v: f32,
    waist: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let pts = [
        D2D_POINT_2F { x: center.x, y: center.y - arm_v },
        D2D_POINT_2F { x: center.x + waist, y: center.y - waist },
        D2D_POINT_2F { x: center.x + arm_h, y: center.y },
        D2D_POINT_2F { x: center.x + waist, y: center.y + waist },
        D2D_POINT_2F { x: center.x, y: center.y + arm_v },
        D2D_POINT_2F { x: center.x - waist, y: center.y + waist },
        D2D_POINT_2F { x: center.x - arm_h, y: center.y },
        D2D_POINT_2F { x: center.x - waist, y: center.y - waist },
    ];
    let br: ID2D1Brush = match windows::core::Interface::cast(brush) {
        Ok(b) => b,
        Err(_) => return,
    };
    fill_polygon(factory, rt, &pts, &br);
}

/// Renders the full 5-stratum Daimon Eclipse sacred-demonic sigil centered at `center`.
pub fn draw_daimon_sigil(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    center: D2D_POINT_2F,
    style: &SigilStyle,
) {
    let r = style.radius.max(8.0);
    let alpha = style.alpha.clamp(0.0, 1.0);
    if alpha <= 0.005 {
        return;
    }
    let eye = style.eye_open.clamp(0.0, 1.0);
    let r_out = r * style.ring_scale.clamp(0.2, 1.3);

    unsafe {
        // Stratum 1: Radial Eclipse Aura
        if style.show_aura {
            let aura_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: c_rgba(0xE6, 0x32, 0x56, 0.28 * alpha) },
                D2D1_GRADIENT_STOP { position: 0.48, color: c_rgba(0xF0, 0xBD, 0x68, 0.09 * alpha) },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0x10, 0x0A, 0x10, 0.0) },
            ];
            let aura_r = r * 1.45;
            if let Some(aura) = make_radial_aura(rt, center, aura_r, &aura_stops) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE { point: center, radiusX: aura_r, radiusY: aura_r },
                    &aura,
                );
            }
        }

        let (
            Ok(br_gold),
            Ok(br_gold_soft),
            Ok(br_gold_bright),
            Ok(br_crimson_edge),
            Ok(br_ivory_edge),
            Ok(br_prism_l),
            Ok(br_prism_r),
            Ok(br_pupil),
            Ok(br_pupil_rim),
            Ok(br_star),
        ) = (
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xF0, 0xBD, 0x68, 0.92), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xF0, 0xBD, 0x68, 0.48), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xF5, 0xD4, 0x8E, 0.95), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xFF, 0x85, 0x9D, 0.48), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xFF, 0xF6, 0xD8, 0.52), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xF2, 0x3B, 0x5E, 0.96), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xFC, 0xE5, 0xB4, 0.96), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0x1A, 0x06, 0x0B, 0.98), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xFF, 0x5C, 0x7C, 0.85), alpha), None),
            rt.CreateSolidColorBrush(&scale_a(c_rgba(0xFF, 0xF6, 0xE0, 0.92), alpha), None),
        )
        else {
            return;
        };

        // Stratum 2: Outer Divine Astrolabe Ring + Cardinal Spikes + Diagonal Studs
        let ring_w = (r * 0.022).max(0.85);
        rt.DrawEllipse(
            &D2D1_ELLIPSE { point: center, radiusX: r_out, radiusY: r_out },
            &br_gold_soft,
            ring_w,
            None,
        );
        rt.DrawEllipse(
            &D2D1_ELLIPSE { point: center, radiusX: r_out * 0.90, radiusY: r_out * 0.90 },
            &br_gold_soft,
            (ring_w * 0.6).max(0.6),
            None,
        );

        let gold_bright_br: ID2D1Brush = match windows::core::Interface::cast(&br_gold_bright) {
            Ok(b) => b,
            Err(_) => return,
        };
        for i in 0..4 {
            let a = style.ring_rot_rad + (i as f32) * (PI * 0.5);
            let ca = a.cos();
            let sa = a.sin();
            let nx = -sa;
            let ny = ca;
            let half_b = r_out * 0.055;
            let r_in = r_out * 0.86;
            let r_mid = r_out * 0.98;
            let r_tip = r_out * 1.18;
            let pts = [
                D2D_POINT_2F { x: center.x + r_tip * ca, y: center.y + r_tip * sa },
                D2D_POINT_2F { x: center.x + r_mid * ca + half_b * nx, y: center.y + r_mid * sa + half_b * ny },
                D2D_POINT_2F { x: center.x + r_in * ca, y: center.y + r_in * sa },
                D2D_POINT_2F { x: center.x + r_mid * ca - half_b * nx, y: center.y + r_mid * sa - half_b * ny },
            ];
            fill_polygon(factory, rt, &pts, &gold_bright_br);
        }

        // Diagonal minor diamond studs (NE / NW / SE / SW)
        let stud_r = (r_out * 0.042).max(1.2);
        for i in 0..4 {
            let a = style.ring_rot_rad + PI * 0.25 + (i as f32) * (PI * 0.5);
            fill_diamond(
                factory,
                rt,
                center.x + r_out * a.cos(),
                center.y + r_out * a.sin(),
                stud_r,
                stud_r,
                &br_gold,
            );
        }

        // Stratum 3: Twin Tapered Crescent Blades (Demonic Crimson Left, Guardian Gold Right)
        let blade_r = r * 0.82;
        let blade_thick = r * 0.20;
        let edge_w = (r * 0.014).max(0.6);

        let left_c = D2D_POINT_2F { x: center.x - style.blade_spread, y: center.y };
        let right_c = D2D_POINT_2F { x: center.x + style.blade_spread, y: center.y };

        if let Some(grad_l) = make_linear_v(
            rt,
            center.y - blade_r,
            center.y + blade_r,
            scale_a(c_rgba(0xFF, 0x4D, 0x6D, 0.98), alpha),
            scale_a(c_rgba(0x9E, 0x14, 0x34, 0.98), alpha),
        ) {
            if let Ok(br_l) = windows::core::Interface::cast::<ID2D1Brush>(&grad_l) {
                fill_tapered_crescent(
                    factory,
                    rt,
                    left_c,
                    blade_r,
                    blade_thick,
                    PI * 0.62 + style.blade_rot_rad,
                    PI * 0.84,
                    &br_l,
                    Some(&br_crimson_edge),
                    edge_w,
                );
            }
        }

        if let Some(grad_r) = make_linear_v(
            rt,
            center.y - blade_r,
            center.y + blade_r,
            scale_a(c_rgba(0xFF, 0xE7, 0xA8, 0.98), alpha),
            scale_a(c_rgba(0xC6, 0x88, 0x2B, 0.98), alpha),
        ) {
            if let Ok(br_r) = windows::core::Interface::cast::<ID2D1Brush>(&grad_r) {
                fill_tapered_crescent(
                    factory,
                    rt,
                    right_c,
                    blade_r,
                    blade_thick,
                    -PI * 0.38 - style.blade_rot_rad,
                    PI * 0.84,
                    &br_r,
                    Some(&br_ivory_edge),
                    edge_w,
                );
            }
        }

        // Stratum 4: Sacred Diamond Sanctuary Frame
        let fw = r * 0.42 * eye.max(0.2);
        let fh = r * 0.56;
        let frame_pts = [
            D2D_POINT_2F { x: center.x, y: center.y - fh },
            D2D_POINT_2F { x: center.x + fw, y: center.y },
            D2D_POINT_2F { x: center.x, y: center.y + fh },
            D2D_POINT_2F { x: center.x - fw, y: center.y },
        ];
        stroke_polygon(factory, rt, &frame_pts, &br_gold_soft, (r * 0.018).max(0.8));
        let apex_r = (r * 0.036).max(1.2);
        fill_diamond(factory, rt, center.x, center.y - fh, apex_r, apex_r, &br_gold_bright);
        fill_diamond(factory, rt, center.x, center.y + fh, apex_r, apex_r, &br_gold_bright);

        // Stratum 5: Faceted Split Daimon Prism Eye & Starburst Cross-Flare
        let pw = r * 0.22 * eye.max(0.12);
        let ph = r * 0.35;
        let left_facet = [
            D2D_POINT_2F { x: center.x, y: center.y - ph },
            D2D_POINT_2F { x: center.x - pw, y: center.y },
            D2D_POINT_2F { x: center.x, y: center.y + ph },
        ];
        let right_facet = [
            D2D_POINT_2F { x: center.x, y: center.y - ph },
            D2D_POINT_2F { x: center.x + pw, y: center.y },
            D2D_POINT_2F { x: center.x, y: center.y + ph },
        ];
        if let Ok(bl) = windows::core::Interface::cast::<ID2D1Brush>(&br_prism_l) {
            fill_polygon(factory, rt, &left_facet, &bl);
        }
        if let Ok(br) = windows::core::Interface::cast::<ID2D1Brush>(&br_prism_r) {
            fill_polygon(factory, rt, &right_facet, &br);
        }

        // Slit pupil
        if eye > 0.15 {
            let sw = r * 0.045 * eye;
            let sh = r * 0.21;
            let pupil_pts = [
                D2D_POINT_2F { x: center.x, y: center.y - sh },
                D2D_POINT_2F { x: center.x + sw, y: center.y },
                D2D_POINT_2F { x: center.x, y: center.y + sh },
                D2D_POINT_2F { x: center.x - sw, y: center.y },
            ];
            if let Ok(bp) = windows::core::Interface::cast::<ID2D1Brush>(&br_pupil) {
                fill_polygon(factory, rt, &pupil_pts, &bp);
            }
            stroke_polygon(factory, rt, &pupil_pts, &br_pupil_rim, (r * 0.013).max(0.6));
        }

        // Blazing 4-point starburst cross-flare
        let arm_h = r * 0.34 * eye;
        let arm_v = r * 0.46 * eye;
        let waist = (r * 0.04).max(1.0);
        if arm_h > 1.0 && arm_v > 1.0 {
            fill_four_point_star(factory, rt, center, arm_h, arm_v, waist, &br_star);
        }
    }
}

/// Draws four crisp L-bracket filigree corner accents inset inside `r`.
pub fn draw_corner_filigree(
    rt: &ID2D1HwndRenderTarget,
    r: D2D_RECT_F,
    arm: f32,
    inset: f32,
    brush: &ID2D1SolidColorBrush,
    stroke: f32,
) {
    let x0 = r.left + inset;
    let y0 = r.top + inset;
    let x1 = r.right - inset;
    let y1 = r.bottom - inset;
    let a = arm.min((x1 - x0) * 0.25).min((y1 - y0) * 0.25).max(2.0);
    unsafe {
        // Top-left
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x0 + a, y: y0 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x0, y: y0 + a }, brush, stroke, None);
        // Top-right
        rt.DrawLine(D2D_POINT_2F { x: x1 - a, y: y0 }, D2D_POINT_2F { x: x1, y: y0 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1, y: y0 }, D2D_POINT_2F { x: x1, y: y0 + a }, brush, stroke, None);
        // Bottom-left
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y1 }, D2D_POINT_2F { x: x0 + a, y: y1 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y1 - a }, D2D_POINT_2F { x: x0, y: y1 }, brush, stroke, None);
        // Bottom-right
        rt.DrawLine(D2D_POINT_2F { x: x1 - a, y: y1 }, D2D_POINT_2F { x: x1, y: y1 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1, y: y1 - a }, D2D_POINT_2F { x: x1, y: y1 }, brush, stroke, None);
    }
}

/// Draws a 3-stop horizontal gradient hairline (`transparent -> color_mid -> transparent`)
/// optionally crowned with a centered filled diamond (`diamond_r > 0.0`).
#[allow(clippy::too_many_arguments)]
pub fn draw_star_divider(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    x1: f32,
    y: f32,
    diamond_r: f32,
    color_mid: D2D1_COLOR_F,
    diamond_brush: &ID2D1SolidColorBrush,
) {
    if x1 <= x0 + 2.0 {
        return;
    }
    let transparent = D2D1_COLOR_F { a: 0.0, ..color_mid };
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: transparent },
        D2D1_GRADIENT_STOP { position: 0.5, color: color_mid },
        D2D1_GRADIENT_STOP { position: 1.0, color: transparent },
    ];
    unsafe {
        if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: x0, y },
                endPoint: D2D_POINT_2F { x: x1, y },
            };
            if let Ok(grad) = rt.CreateLinearGradientBrush(&props, None, &col) {
                rt.DrawLine(
                    D2D_POINT_2F { x: x0, y },
                    D2D_POINT_2F { x: x1, y },
                    &grad,
                    1.0,
                    None,
                );
            }
        }
    }
    if diamond_r > 0.5 {
        fill_diamond(factory, rt, (x0 + x1) * 0.5, y, diamond_r, diamond_r, diamond_brush);
    }
}
