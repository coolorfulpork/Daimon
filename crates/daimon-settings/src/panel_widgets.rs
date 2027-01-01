// SPDX-License-Identifier: Apache-2.0
//! Hand-crafted glass controls and Daimon signature visualizations on Direct2D 1.1:
//! spring switches, glowing sliders with bouncing value pills, keycaps, ripples,
//! top inner specular highlight arcs, crimson glass memory vial, live candidate
//! preview, and zeroized pure-D2D text inputs.

use crate::emblem;
use crate::panel_math::{approach, ease_rise, saturate, AmbientMoteField, AstrolabeRig, RectF};
use crate::panel_theme::{fade, lerp_color, with_alpha, PanelTheme, UiSkin};
use crate::settings_store::zeroize_string;
use std::f32::consts::PI;
use std::mem::ManuallyDrop;
use windows::core::{Interface, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1, ID2D1Geometry, ID2D1LinearGradientBrush,
    ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteTextFormat, DWRITE_TEXT_METRICS};

pub fn make_vgrad(
    ctx: &ID2D1DeviceContext,
    y0: f32,
    y1: f32,
    top: D2D1_COLOR_F,
    bot: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: top,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: bot,
        },
    ];
    unsafe {
        let rt: &ID2D1RenderTarget = ctx;
        let col = rt
            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
            endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
        };
        ctx.CreateLinearGradientBrush(&props, None, &col).ok()
    }
}

pub fn fill_round_rect_vgrad(
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    top: D2D1_COLOR_F,
    bot: D2D1_COLOR_F,
) {
    if r.w <= 0.0 || r.h <= 0.0 || (top.a <= 0.001 && bot.a <= 0.001) {
        return;
    }
    if let Some(grad) = make_vgrad(ctx, r.y, r.y + r.h, top, bot) {
        unsafe {
            ctx.FillRoundedRectangle(&r.rounded(radius), &grad);
        }
    }
}

pub fn fill_round_rect(ctx: &ID2D1DeviceContext, r: RectF, radius: f32, col: D2D1_COLOR_F) {
    if r.w <= 0.0 || r.h <= 0.0 || col.a <= 0.001 {
        return;
    }
    unsafe {
        if let Ok(br) = ctx.CreateSolidColorBrush(&col, None) {
            ctx.FillRoundedRectangle(&r.rounded(radius), &br);
        }
    }
}

pub fn stroke_round_rect(
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    col: D2D1_COLOR_F,
    thickness: f32,
) {
    if r.w <= 0.0 || r.h <= 0.0 || col.a <= 0.001 {
        return;
    }
    unsafe {
        if let Ok(br) = ctx.CreateSolidColorBrush(&col, None) {
            ctx.DrawRoundedRectangle(&r.rounded(radius), &br, thickness, None);
        }
    }
}

/// Top edge + upper rounded corner 1px inner specular highlight (ported from `draw2d.cpp`).
pub fn top_inner_highlight(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    col: D2D1_COLOR_F,
) {
    let x0 = r.x + 0.5;
    let x1 = r.x + r.w - 0.5;
    let y0 = r.y + 0.5;
    if x1 <= x0 || r.h <= 1.0 || col.a <= 0.001 {
        return;
    }
    let rad = (radius - 0.5).min(0.5 * (x1 - x0).min(r.h - 1.0));
    unsafe {
        let Ok(br) = ctx.CreateSolidColorBrush(&col, None) else {
            return;
        };
        if rad <= 0.5 {
            ctx.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x1, y: y0 }, &br, 1.0, None);
            return;
        }
        let Ok(geom) = factory.CreatePathGeometry() else {
            return;
        };
        let Ok(sink) = geom.Open() else {
            return;
        };
        sink.BeginFigure(D2D_POINT_2F { x: x0, y: y0 + rad }, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: x0 + rad, y: y0 },
            size: D2D_SIZE_F {
                width: rad,
                height: rad,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddLine(D2D_POINT_2F { x: x1 - rad, y: y0 });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: x1, y: y0 + rad },
            size: D2D_SIZE_F {
                width: rad,
                height: rad,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sink.Close();
        ctx.DrawGeometry(&geom, &br, 1.0, None);
    }
}

pub fn soft_blob(
    ctx: &ID2D1DeviceContext,
    center: (f32, f32),
    radius: f32,
    col: D2D1_COLOR_F,
    layers: usize,
) {
    let layers = layers.max(4);
    let base_a = col.a;
    if base_a <= 0.002 || radius <= 0.5 {
        return;
    }
    let Ok(br) = (unsafe { ctx.CreateSolidColorBrush(&col, None) }) else {
        return;
    };
    for i in (1..=layers).rev() {
        let k = i as f32 / layers as f32;
        let a = base_a * (1.0 - k) * (1.0 - k) * 0.5;
        if a <= 0.002 {
            continue;
        }
        unsafe {
            br.SetColor(&with_alpha(col, a));
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: center.0,
                        y: center.1,
                    },
                    radiusX: radius * k,
                    radiusY: radius * k,
                },
                &br,
            );
        }
    }
}

pub fn draw_ripple(
    ctx: &ID2D1DeviceContext,
    center: (f32, f32),
    host: RectF,
    t01: f32,
    th: &PanelTheme,
) {
    let base = host.w.max(host.h);
    let t = saturate(t01);
    let r = t * base * 1.72 * 0.5;
    if r <= 0.5 {
        return;
    }
    let fade_out = (1.0 - t) * (1.0 - t * 0.35);
    // Soft center radial liquid bloom
    soft_blob(ctx, center, r * 0.85, fade(th.ripple, fade_out * 0.55), 10);
    // Dual-ring liquid refraction shockwave (sharp outer specular crest + lagging inner bloom)
    let r_inner = ((t - 0.14).max(0.0)) * base * 1.62 * 0.5;
    unsafe {
        let outer_c = D2D1_COLOR_F {
            r: if th.night { 1.0 } else { th.accent_a.r },
            g: if th.night { 0.97 } else { th.accent_a.g },
            b: if th.night { 1.0 } else { th.accent_a.b },
            a: (1.0 - t) * (if th.night { 0.42 } else { 0.28 }),
        };
        if let Ok(br) = ctx.CreateSolidColorBrush(&outer_c, None) {
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: center.0, y: center.1 },
                    radiusX: r,
                    radiusY: r,
                },
                &br,
                1.6 - 0.7 * t,
                None,
            );
        }
        if r_inner > 1.0 {
            let inner_c = fade(th.accent_a, (1.0 - t) * 0.36);
            if let Ok(br2) = ctx.CreateSolidColorBrush(&inner_c, None) {
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: center.0, y: center.1 },
                        radiusX: r_inner,
                        radiusY: r_inner,
                    },
                    &br2,
                    2.4 - 1.1 * t,
                    None,
                );
            }
        }
    }
}

/// Renders zero-allocation ambient orbital light motes clipped cleanly inside `bounds`.
pub fn draw_ambient_motes(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    field: &AmbientMoteField,
    bounds: RectF,
    th: &PanelTheme,
    ga: f32,
    s: f32,
) {
    if ga <= 0.01 || bounds.w < 20.0 || bounds.h < 20.0 {
        return;
    }
    unsafe {
        ctx.PushAxisAlignedClip(&bounds.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    let scale_a = if th.night { 0.58 } else { 0.36 } * ga;
    for (i, m) in field.motes.iter().enumerate() {
        let px = if m.x == 0.0 && m.y == 0.0 {
            bounds.x + m.anchor_u * bounds.w
        } else {
            m.x
        };
        let py = if m.x == 0.0 && m.y == 0.0 {
            bounds.y + m.anchor_v * bounds.h
        } else {
            m.y
        };
        let twinkle = 0.58 + 0.42 * (field.time * (1.2 + m.orbit_spd) + m.phase).sin();
        let alpha = (m.alpha_base * twinkle * scale_a).clamp(0.0, 0.72);
        if alpha <= 0.015 {
            continue;
        }
        let col = if i % 4 == 0 {
            th.gold
        } else if i % 3 == 0 {
            th.accent_a
        } else if th.night {
            D2D1_COLOR_F { r: 0.96, g: 0.94, b: 1.0, a: 1.0 }
        } else {
            D2D1_COLOR_F { r: 0.58, g: 0.40, b: 0.16, a: 1.0 }
        };
        let r_pt = m.radius * s;
        if i % 7 == 0 && r_pt >= 1.5 * s {
            fill_sparkle_star4(factory, ctx, px, py, r_pt * 2.1, r_pt * 0.58, fade(col, alpha * 0.92));
        } else {
            soft_blob(ctx, (px, py), r_pt * 2.6, fade(col, alpha * 0.45), 3);
            unsafe {
                if let Ok(br) = ctx.CreateSolidColorBrush(&fade(col, alpha), None) {
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: px, y: py },
                            radiusX: r_pt * 0.68,
                            radiusY: r_pt * 0.68,
                        },
                        &br,
                    );
                }
            }
        }
    }
    unsafe {
        ctx.PopAxisAlignedClip();
    }
}

pub fn draw_text(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    pos: (f32, f32),
    max_w: f32,
    max_h: f32,
    col: D2D1_COLOR_F,
) {
    if text.is_empty() || col.a <= 0.002 {
        return;
    }
    let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
    unsafe {
        let (Ok(layout), Ok(br)) = (
            dwrite.CreateTextLayout(&wide, fmt, max_w.max(8.0), max_h.max(8.0)),
            ctx.CreateSolidColorBrush(&col, None),
        ) else {
            return;
        };
        ctx.DrawTextLayout(
            D2D_POINT_2F { x: pos.0, y: pos.1 },
            &layout,
            &br,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
}

#[allow(dead_code)]
pub fn draw_text_spaced(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    pos: (f32, f32),
    col: D2D1_COLOR_F,
    spacing: f32,
) -> f32 {
    if text.is_empty() || col.a <= 0.002 {
        return 0.0;
    }
    let Ok(br) = (unsafe { ctx.CreateSolidColorBrush(&col, None) }) else {
        return 0.0;
    };
    let mut x = pos.0;
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        let s = ch.encode_utf8(&mut buf);
        let wide: Vec<u16> = HSTRING::from(s as &str).as_wide().to_vec();
        if let Ok(layout) = unsafe { dwrite.CreateTextLayout(&wide, fmt, 256.0, 128.0) } {
            let mut m = DWRITE_TEXT_METRICS::default();
            if unsafe { layout.GetMetrics(&mut m) }.is_ok() {
                unsafe {
                    ctx.DrawTextLayout(
                        D2D_POINT_2F { x, y: pos.1 },
                        &layout,
                        &br,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                x += m.widthIncludingTrailingWhitespace + spacing;
            }
        }
    }
    (x - pos.0 - spacing.max(0.0)).max(0.0)
}

pub fn draw_text_centered(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: RectF,
    col: D2D1_COLOR_F,
) {
    if text.is_empty() || col.a <= 0.002 {
        return;
    }
    let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
    unsafe {
        let (Ok(layout), Ok(br)) = (
            dwrite.CreateTextLayout(&wide, fmt, r.w.max(8.0), r.h.max(8.0)),
            ctx.CreateSolidColorBrush(&col, None),
        ) else {
            return;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut m).is_ok() {
            let x = r.x + (r.w - m.widthIncludingTrailingWhitespace) * 0.5;
            let y = r.y + (r.h - m.height) * 0.5 - 0.5;
            ctx.DrawTextLayout(
                D2D_POINT_2F { x, y },
                &layout,
                &br,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }
}

/// Harmonic spring toggle switch ported from `widgets.cpp`.
#[allow(clippy::too_many_arguments)]
pub fn draw_spring_switch(
    ctx: &ID2D1DeviceContext,
    r: RectF,
    s: f32,
    on: bool,
    anim: &mut f32,
    vel: &mut f32,
    press: f32,
    th: &PanelTheme,
    hovered: bool,
    spring: bool,
    dt: f32,
    ga: f32,
) {
    let dt = if dt <= 0.0 {
        1.0 / 60.0
    } else {
        dt.min(0.1)
    };
    let target = if on { 1.0 } else { 0.0 };
    if spring {
        let acc = (target - *anim) * 260.0 - *vel * 22.0;
        *vel += acc * dt;
        *anim += *vel * dt;
        if (*anim - target).abs() < 0.002 && vel.abs() < 0.02 {
            *anim = target;
            *vel = 0.0;
        }
        if *anim < -0.22 {
            *anim = -0.22;
            *vel = 0.0;
        }
        if *anim > 1.22 {
            *anim = 1.22;
            *vel = 0.0;
        }
    } else {
        *anim = approach(*anim, target, 20.0, dt);
        *vel = 0.0;
    }

    let t = saturate(*anim);
    let rr = r.h * 0.5;

    fill_round_rect(ctx, r, rr, fade(th.track, ga));
    if t > 0.002 {
        fill_round_rect_vgrad(ctx, r, rr, fade(th.accent_a, t * ga), fade(th.accent_b, t * ga));
    }
    if hovered {
        fill_round_rect(ctx, r, rr, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.05 * ga });
    }

    let base_h = r.h - 6.0 * s;
    let vel_stretch = (vel.abs() * 0.055).min(0.42);
    let knob_w = base_h * (1.0 + vel_stretch) + 2.2 * s * press;
    let knob_h = base_h * (1.0 - vel_stretch * 0.24);
    let margin = 3.0 * s;
    let travel = r.w - margin * 2.0 - base_h;
    let center_x = r.x + margin + base_h * 0.5 + travel * *anim;
    let kx = center_x - knob_w * 0.5;
    let ky = r.y + (r.h - knob_h) * 0.5;
    let krect = RectF::new(kx, ky, knob_w, knob_h);

    soft_blob(
        ctx,
        (center_x, ky + knob_h * 0.5 + 2.0 * s),
        base_h * 0.78,
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.48 * ga },
        8,
    );
    let knob_col = fade(lerp_color(th.knob, th.knob_on, t), ga);
    fill_round_rect(ctx, krect, knob_h * 0.5, knob_col);
    // Crisp specular inner core glint inside thumb
    let inner_r = RectF::new(kx + 1.5 * s, ky + 1.0 * s, (knob_w - 3.0 * s).max(2.0), (knob_h * 0.46).max(2.0));
    fill_round_rect(
        ctx,
        inner_r,
        inner_r.h * 0.5,
        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (0.28 + 0.14 * t) * ga },
    );
}

/// Leibox liquid-glass slider: clean pill track with a morphing thumb that sits
/// as a frosted pearl pill at rest and expands into a wide crystal-clear
/// refractive lens magnifying the track while held/dragged.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_slider(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    mono_fmt: &IDWriteTextFormat,
    r: RectF,
    s: f32,
    th: &PanelTheme,
    vmin: f32,
    vmax: f32,
    value: f32,
    press: f32,
    stretch: f32,
    label: &str,
    pop: f32,
    hovered: bool,
    active: bool,
    ga: f32,
) {
    let pop_scale = if pop > 0.0 {
        let q = 1.0 - pop;
        1.0 + 0.10 * (q * PI).sin()
    } else {
        1.0
    };
    let range = (vmax - vmin).max(1e-5);
    let p = saturate((value - vmin) / range);

    let pill_w = 68.0 * s;
    let gap = 14.0 * s;
    let x0 = r.x;
    let x1 = (r.x + r.w - pill_w - gap).max(x0 + 52.0 * s);
    let track_w = x1 - x0;
    let cy = r.y + r.h * 0.5;

    // 1. Clean pill track (recessed neutral glass rail, no decorative dots)
    let track_h = 10.0 * s;
    let track = RectF::new(x0, cy - track_h * 0.5, track_w, track_h);
    fill_round_rect(ctx, track, track_h * 0.5, fade(th.track, ga));
    stroke_round_rect(
        ctx,
        track,
        track_h * 0.5,
        if th.night {
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 * ga }
        } else {
            D2D1_COLOR_F { r: 0.16, g: 0.12, b: 0.10, a: 0.12 * ga }
        },
        0.9,
    );

    // 2. Smooth horizontal accent fill ending at the thumb center
    let fill_x = x0 + track_w * p;
    let draw_accent_fill = |tx: f32, tw: f32, th_h: f32, end_x: f32, alpha: f32| {
        if end_x <= tx + 1.0 || alpha <= 0.002 {
            return;
        }
        let fw = (end_x - tx).max(th_h).min(tw);
        let fill_r = RectF::new(tx, cy - th_h * 0.5, fw, th_h);
        let rt: &ID2D1RenderTarget = ctx;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: fade(th.accent_b, alpha) },
            D2D1_GRADIENT_STOP { position: 1.0, color: fade(th.accent_a, alpha) },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: fill_r.x, y: cy },
                    endPoint: D2D_POINT_2F { x: fill_r.x + fill_r.w, y: cy },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillRoundedRectangle(&fill_r.rounded(th_h * 0.5), &br);
                }
            }
        }
    };
    draw_accent_fill(x0, track_w, track_h, fill_x, ga);

    // 2b. Traveling luminous sheen crest along filled track when hovered/dragged
    if (hovered || active) && fill_x > x0 + 12.0 * s {
        let fw = (fill_x - x0).max(track_h);
        let travel_u = ((value * 0.37 + stretch * 1.4).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        let sx = x0 + fw * travel_u;
        let sw = (fw * 0.34).clamp(12.0 * s, 44.0 * s);
        let sheen_r = RectF::new((sx - sw * 0.5).max(x0), cy - track_h * 0.5, sw.min(fw), track_h);
        let sheen_a = if active { 0.42 } else { 0.22 } * ga;
        let rt: &ID2D1RenderTarget = ctx;
        let s_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
            D2D1_GRADIENT_STOP { position: 0.5, color: D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: sheen_a } },
            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&s_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: sheen_r.x, y: cy },
                    endPoint: D2D_POINT_2F { x: sheen_r.x + sheen_r.w, y: cy },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillRoundedRectangle(&sheen_r.rounded(track_h * 0.5), &br);
                }
            }
        }
    }

    // 3. Morphing Leibox Liquid-Glass Pill Thumb (frosted white pill -> wide clear lens)
    let press_raw = press.clamp(-0.12, 1.15);
    let pc = saturate(press_raw);
    let frost = 1.0 - pc;
    let clear = 1.0 - frost;

    let sx = 1.0 + stretch.abs().clamp(0.0, 0.08);
    let sy = 1.0 - stretch.abs().clamp(0.0, 0.08) * 0.45;
    let base_w = (32.0 + (54.0 - 32.0) * press_raw) * s * sx;
    let base_h = (18.0 + (28.0 - 18.0) * press_raw) * s * sy;
    let shift_x = stretch * -14.0 * s;
    let inset = base_w * 0.5 * (1.0 - 0.36 * pc);
    let cx = (fill_x + shift_x).clamp(x0 + inset, (x1 - inset).max(x0 + inset));
    let lens = RectF::new(cx - base_w * 0.5, cy - base_h * 0.5, base_w, base_h);
    let lr = (base_h * 0.5).min(base_w * 0.5);

    // Soft elevated shadow under the glass lens
    soft_blob(
        ctx,
        (cx, cy + (1.8 + 2.8 * pc) * s),
        base_h * (0.72 + 0.38 * pc),
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: (0.18 + 0.16 * pc) * ga },
        8,
    );
    if hovered || active {
        soft_blob(
            ctx,
            (cx, cy),
            base_w * 0.58,
            fade(th.accent, (if active { 0.22 } else { 0.11 }) * ga),
            6,
        );
    }

    // Clear glass optical interior: refracted/magnified track inside lens clip
    if clear > 0.02 {
        unsafe {
            if let (Ok(clip_g), Ok(layer)) = (
                factory.CreateRoundedRectangleGeometry(&lens.rounded(lr)),
                ctx.CreateLayer(None),
            ) {
                let mut lp = D2D1_LAYER_PARAMETERS {
                    contentBounds: lens.to_d2d(),
                    geometricMask: ManuallyDrop::new(clip_g.cast::<ID2D1Geometry>().ok()),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);

                // Subtle translucent glass body backing
                fill_round_rect(
                    ctx,
                    lens,
                    lr,
                    D2D1_COLOR_F {
                        r: if th.night { 0.12 } else { 0.96 },
                        g: if th.night { 0.10 } else { 0.96 },
                        b: if th.night { 0.14 } else { 0.98 },
                        a: (if th.night { 0.30 } else { 0.34 }) * clear * ga,
                    },
                );

                // Magnified refracted track & accent fill passing through the liquid lens
                let mag_h = track_h * (1.0 + 0.38 * clear);
                let mag_track = RectF::new(x0 - 12.0 * s, cy - mag_h * 0.5, track_w + 24.0 * s, mag_h);
                fill_round_rect(ctx, mag_track, mag_h * 0.5, fade(th.track, (0.95 * clear) * ga));
                draw_accent_fill(x0 - 12.0 * s, track_w + 24.0 * s, mag_h, fill_x + (cx - fill_x) * 0.15, clear * ga);

                // Subtle curved inner bezel darkening + dispersion fringes at left/right lens walls
                let fringe_w = 2.6 * s;
                stroke_round_rect(
                    ctx,
                    RectF::new(lens.x + 1.1 * s, lens.y + 1.1 * s, lens.w - 2.2 * s, lens.h - 2.2 * s),
                    (lr - 1.1 * s).max(1.0),
                    D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.16 * clear * ga },
                    fringe_w,
                );
                // Clean monochrome specular inner rim (no chromatic dispersion)
                stroke_round_rect(
                    ctx,
                    RectF::new(lens.x + 1.0 * s, lens.y + 1.0 * s, lens.w - 2.0 * s, lens.h - 2.0 * s),
                    (lr - 1.0 * s).max(1.0),
                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 * clear * ga },
                    1.2 * s,
                );

                // Bright bottom caustic bounce inside lens
                if let Some(bg) = make_vgrad(
                    ctx,
                    lens.y + lens.h * 0.56,
                    lens.y + lens.h,
                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                    D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: 0.34 * clear * ga },
                ) {
                    ctx.FillRoundedRectangle(&lens.rounded(lr), &bg);
                }

                ctx.PopLayer();
                ManuallyDrop::drop(&mut lp.geometricMask);
                ManuallyDrop::drop(&mut lp.opacityBrush);
            }
        }
    }

    // Resting frosted pearl-white pill overlay (smoothly cross-fades to transparent when held)
    if frost > 0.01 {
        fill_round_rect_vgrad(
            ctx,
            lens,
            lr,
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.99 * frost * ga },
            D2D1_COLOR_F { r: 0.90, g: 0.91, b: 0.94, a: 0.98 * frost * ga },
        );
        stroke_round_rect(
            ctx,
            lens,
            lr,
            if th.night {
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.45 * frost * ga }
            } else {
                D2D1_COLOR_F { r: 0.16, g: 0.12, b: 0.10, a: 0.22 * frost * ga }
            },
            0.95,
        );
    }

    // Crisp liquid-glass rim highlight & top specular arc (brightest when clear lens is open)
    if clear > 0.02 || hovered {
        let rim_a = (0.38 * if hovered { 1.0 } else { 0.0 } + 0.88 * clear).min(0.95) * ga;
        stroke_round_rect(
            ctx,
            lens,
            lr,
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: rim_a * if th.night { 0.82 } else { 0.96 } },
            (1.1 + 0.35 * clear).max(1.0),
        );
        top_inner_highlight(
            factory,
            ctx,
            RectF::new(lens.x + 1.0, lens.y + 0.8, lens.w - 2.0, lens.h - 1.6),
            (lr - 0.8).max(1.0),
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (0.45 + 0.48 * clear) * ga },
        );
    }

    // 4. Bouncing crystal value pill on the right
    let pill_h = 26.0 * s * pop_scale;
    let hw = pill_w * 0.5 * pop_scale;
    let pill_cx = r.x + r.w - pill_w * 0.5;
    let pill = RectF::new(pill_cx - hw, cy - pill_h * 0.5, hw * 2.0, pill_h);
    fill_round_rect(ctx, pill, 8.0 * s, fade(if active || hovered { th.accent_soft } else { th.chip_bg }, ga));
    stroke_round_rect(
        ctx,
        pill,
        8.0 * s,
        fade(if active || hovered { th.accent_rim } else { th.hair }, ga),
        1.0,
    );
    draw_text_centered(ctx, dwrite, mono_fmt, label, pill, fade(th.accent_ink, ga));
}

pub fn kbd_size(dwrite: &IDWriteFactory, mono_fmt: &IDWriteTextFormat, s: f32, label: &str) -> (f32, f32) {
    let wide: Vec<u16> = HSTRING::from(label).as_wide().to_vec();
    let tw = unsafe {
        dwrite
            .CreateTextLayout(&wide, mono_fmt, 256.0, 64.0)
            .ok()
            .and_then(|l| {
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m).ok()?;
                Some(m.widthIncludingTrailingWhitespace)
            })
            .unwrap_or(24.0)
    };
    (tw + 16.0 * s + 2.0, 11.5 * s * 1.34 + 8.0 * s + 2.0)
}

pub fn draw_kbd(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    mono_fmt: &IDWriteTextFormat,
    r: RectF,
    s: f32,
    th: &PanelTheme,
    label: &str,
    ga: f32,
) {
    fill_round_rect(ctx, r, 7.0 * s, fade(th.chip_bg, ga));
    stroke_round_rect(ctx, r, 7.0 * s, fade(th.hair, ga), 1.0);
    draw_text_centered(ctx, dwrite, mono_fmt, label, r, fade(th.ink2, ga));
}

#[allow(clippy::too_many_arguments)]
pub fn draw_pill_button(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    r: RectF,
    label: &str,
    selected: bool,
    hovered: bool,
    th: &PanelTheme,
    ga: f32,
) {
    let rad = r.h * 0.5;
    let (bg_t, bg_b) = if selected {
        (fade(th.accent_soft, ga * 1.25), fade(th.accent_soft, ga * 0.72))
    } else if hovered {
        (fade(th.rail_hover, ga * 1.15), fade(th.rail_hover, ga * 0.75))
    } else {
        (fade(th.chip_bg, ga * 1.05), fade(th.chip_bg, ga * 0.72))
    };
    let border = if selected {
        fade(th.accent_rim, ga)
    } else if hovered {
        fade(th.glass_line, ga * 0.7)
    } else {
        fade(th.hair, ga)
    };
    let fg = if selected {
        if th.night { fade(th.accent_ink, ga) } else { fade(th.accent, ga) }
    } else {
        fade(th.ink2, ga)
    };
    fill_round_rect_vgrad(ctx, r, rad, bg_t, bg_b);
    stroke_round_rect(ctx, r, rad, border, if selected { 1.15 } else { 0.95 });
    if selected || hovered {
        let inner = RectF::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
        stroke_round_rect(
            ctx,
            inner,
            (rad - 1.0).max(1.0),
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: (if th.night { 0.16 } else { 0.48 }) * ga,
            },
            0.85,
        );
    }
    draw_text_centered(ctx, dwrite, fmt, label, r, fg);
}

/// Leibox `liquid-glass-button` renderer (clear & tinted variants) with convex
/// optical bevel wall, diffused floating drop shadow, cursor-directed rim
/// light, inner caustic glow, and gel swell/pull transform support.
#[allow(clippy::too_many_arguments)]
pub fn draw_liquid_glass_button(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    base_r: RectF,
    label: &str,
    primary: bool,
    hovered: bool,
    pressed: bool,
    scale_xy: (f32, f32),
    pull_xy: (f32, f32),
    cursor_local: (f32, f32),
    th: &PanelTheme,
    ga: f32,
) {
    let cx = base_r.x + base_r.w * 0.5 + pull_xy.0;
    let cy = base_r.y + base_r.h * 0.5 + pull_xy.1;
    let rw = base_r.w * scale_xy.0.clamp(0.88, 1.18);
    let rh = base_r.h * scale_xy.1.clamp(0.88, 1.18);
    let r = RectF::new(cx - rw * 0.5, cy - rh * 0.5, rw, rh);
    let rad = r.h * 0.5;
    let rt: &ID2D1RenderTarget = ctx;

    // 1. Diffused soft floating drop shadow beneath convex glass pill
    let sh_off = if pressed { 1.8 } else if hovered { 4.2 } else { 2.8 };
    let sh_alpha = if th.night {
        if pressed { 0.34 } else if hovered { 0.44 } else { 0.32 }
    } else {
        if pressed { 0.14 } else if hovered { 0.22 } else { 0.16 }
    };
    soft_blob(
        ctx,
        (cx, cy + sh_off),
        (r.h * 0.92).max(16.0),
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: sh_alpha * ga },
        8,
    );

    if primary {
        // Tinted liquid glass: rich saturated core thinning into luminous rim
        let top = if hovered || pressed {
            lerp_color(th.btn_top, D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.97, a: 1.0 }, if pressed { 0.22 } else { 0.14 })
        } else {
            th.btn_top
        };
        let bot = if hovered || pressed {
            lerp_color(th.btn_bot, th.btn_top, if pressed { 0.20 } else { 0.12 })
        } else {
            th.btn_bot
        };
        fill_round_rect_vgrad(ctx, r, rad, fade(top, ga * 0.96), fade(bot, ga * 0.98));

        // Optical convex inner bevel band
        if r.w > 12.0 && r.h > 10.0 {
            let bevel_r = RectF::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0);
            stroke_round_rect(
                ctx,
                bevel_r,
                (rad - 2.0).max(1.0),
                D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.96, a: (if hovered { 0.34 } else { 0.22 }) * ga },
                2.0,
            );
            // Upper dome glossy specular sheen
            let dome = RectF::new(r.x + 4.0, r.y + 1.5, r.w - 8.0, (r.h * 0.44).max(6.0));
            fill_round_rect_vgrad(
                ctx,
                dome,
                dome.h * 0.5,
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (if hovered { 0.34 } else { 0.24 }) * ga },
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
            );
        }
    } else {
        // Clear liquid glass: transparent convex lens with thick curved refraction bevel wall
        let base_top = if th.night {
            D2D1_COLOR_F { r: 0.92, g: 0.94, b: 0.98, a: (if hovered { 0.18 } else { 0.11 }) * ga }
        } else {
            D2D1_COLOR_F { r: 1.00, g: 1.00, b: 1.00, a: (if hovered { 0.78 } else { 0.64 }) * ga }
        };
        let base_bot = if th.night {
            D2D1_COLOR_F { r: 0.18, g: 0.14, b: 0.20, a: (if hovered { 0.42 } else { 0.34 }) * ga }
        } else {
            D2D1_COLOR_F { r: 0.85, g: 0.83, b: 0.80, a: (if hovered { 0.64 } else { 0.52 }) * ga }
        };
        fill_round_rect_vgrad(ctx, r, rad, base_top, base_bot);

        // Optical inner wall ring (`innerBand` + `deepBand`) creating thick liquid lens edge
        if r.w > 12.0 && r.h > 10.0 {
            let wall = RectF::new(r.x + 1.8, r.y + 1.8, r.w - 3.6, r.h - 3.6);
            stroke_round_rect(
                ctx,
                wall,
                (rad - 1.8).max(1.0),
                if th.night {
                    D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.28 * ga }
                } else {
                    D2D1_COLOR_F { r: 0.20, g: 0.16, b: 0.18, a: 0.16 * ga }
                },
                3.0,
            );
            let inner_hi = RectF::new(r.x + 3.4, r.y + 3.2, r.w - 6.8, r.h - 6.4);
            stroke_round_rect(
                ctx,
                inner_hi,
                (rad - 3.2).max(1.0),
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (if th.night { 0.18 } else { 0.62 }) * ga },
                1.0,
            );
            let dome = RectF::new(r.x + 4.0, r.y + 1.5, r.w - 8.0, (r.h * 0.42).max(6.0));
            fill_round_rect_vgrad(
                ctx,
                dome,
                dome.h * 0.5,
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (if th.night { 0.22 } else { 0.54 }) * ga },
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
            );
        }
    }

    // 2. Cursor-directed luminous glass rim + dispersion echo
    let rim_col = if primary {
        D2D1_COLOR_F { r: 1.0, g: 0.90, b: 0.92, a: (if hovered { 0.72 } else { 0.46 }) * ga }
    } else if th.night {
        D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.98, a: (if hovered { 0.56 } else { 0.34 }) * ga }
    } else {
        D2D1_COLOR_F { r: 0.22, g: 0.16, b: 0.14, a: (if hovered { 0.34 } else { 0.22 }) * ga }
    };
    stroke_round_rect(ctx, r, rad, rim_col, if hovered { 1.2 } else { 1.0 });

    if hovered || pressed {
        let gx = cursor_local.0.clamp(r.x, r.x + r.w);
        let gy = cursor_local.1.clamp(r.y, r.y + r.h);
        let span = r.w.max(r.h) * 0.72;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (if pressed { 0.72 } else { 0.46 }) * ga } },
            D2D1_GRADIENT_STOP { position: 0.45, color: D2D1_COLOR_F { r: 0.72, g: 0.90, b: 1.0, a: 0.18 * ga } },
            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: gx, y: gy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: span,
                    radiusY: span * 0.65,
                };
                if let Ok(br) = ctx.CreateRadialGradientBrush(&props, None, &col) {
                    ctx.DrawRoundedRectangle(&r.rounded(rad), &br, 1.5, None);
                }
            }
        }
    }

    top_inner_highlight(
        factory,
        ctx,
        r,
        rad,
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: (if primary { 0.56 } else if th.night { 0.48 } else { 0.90 }) * ga,
        },
    );

    let fg = if primary { fade(th.btn_text, ga) } else { fade(th.ink, ga) };
    draw_text_centered(ctx, dwrite, fmt, label, r, fg);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_glass_button(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    r: RectF,
    label: &str,
    primary: bool,
    hovered: bool,
    th: &PanelTheme,
    ga: f32,
) {
    let sc = if hovered { (1.03, 1.04) } else { (1.0, 1.0) };
    draw_liquid_glass_button(
        factory,
        ctx,
        dwrite,
        fmt,
        r,
        label,
        primary,
        hovered,
        false,
        sc,
        (0.0, 0.0),
        (r.x + r.w * 0.5, r.y + r.h * 0.35),
        th,
        ga,
    );
}

/// Glossy crystal glass sheen overlay: angled diagonal specular ribbon,
/// top crown gloss band, and subtle lower inner bounce rim clipped inside `r`.
pub fn draw_glass_sheen(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    night: bool,
    ga: f32,
) {
    if r.w < 16.0 || r.h < 16.0 || ga <= 0.01 {
        return;
    }
    let rt: &ID2D1RenderTarget = ctx;
    unsafe {
        let Ok(clip_geom) = factory.CreateRoundedRectangleGeometry(&r.rounded(radius)) else {
            return;
        };
        let mut lp = D2D1_LAYER_PARAMETERS {
            contentBounds: r.to_d2d(),
            geometricMask: ManuallyDrop::new(clip_geom.cast::<ID2D1Geometry>().ok()),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        if let Ok(layer) = ctx.CreateLayer(None) {
            ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);

            // 1. Top crown gloss band (22% height)
            let top_h = (r.h * 0.22).clamp(14.0, 92.0);
            if let Some(tg) = make_vgrad(
                ctx,
                r.y,
                r.y + top_h,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.99,
                    b: 1.0,
                    a: (if night { 0.135 } else { 0.42 }) * ga,
                },
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
            ) {
                ctx.FillRectangle(
                    &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                        left: r.x,
                        top: r.y,
                        right: r.x + r.w,
                        bottom: r.y + top_h,
                    },
                    &tg,
                );
            }

            // 2. Sharp crystal-cut diagonal specular ribbons
            let stops = if night {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.18, color: D2D1_COLOR_F { r: 0.96, g: 0.98, b: 1.0, a: 0.115 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.24, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.02 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.60, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 0.94, g: 0.98, b: 1.0, a: 0.062 * ga } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                ]
            } else {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.19, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.34 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.27, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.05 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.60, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 1.0, g: 0.99, b: 0.96, a: 0.18 * ga } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                ]
            };
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: r.x, y: r.y },
                    endPoint: D2D_POINT_2F { x: r.x + r.w * 0.85, y: r.y + r.h },
                };
                if let Ok(grad) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillRectangle(&r.to_d2d(), &grad);
                }
            }

            // 3. Lower subtle inner bounce highlight
            if let Ok(bb) = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.94,
                    b: 0.97,
                    a: (if night { 0.085 } else { 0.36 }) * ga,
                },
                None,
            ) {
                ctx.DrawLine(
                    D2D_POINT_2F { x: r.x + radius, y: r.y + r.h - 1.2 },
                    D2D_POINT_2F { x: r.x + r.w - radius, y: r.y + r.h - 1.2 },
                    &bb,
                    1.0,
                    None,
                );
            }

            ctx.PopLayer();
        }
        ManuallyDrop::drop(&mut lp.geometricMask);
        ManuallyDrop::drop(&mut lp.opacityBrush);
    }
}

/// Crisp dual-bevel glass border with neutral monochrome cursor-tracking specular glint.
#[allow(clippy::too_many_arguments)]
pub fn draw_crystal_border(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    th: &PanelTheme,
    specular_rim: bool,
    cursor_local: (f32, f32),
    ga: f32,
) {
    let rt: &ID2D1RenderTarget = ctx;
    // Crisp outer specular bevel
    stroke_round_rect(ctx, r, radius, fade(th.glass_line, ga), 1.3);
    // Subtle recessed inner depth ring
    if r.w > 8.0 && r.h > 8.0 {
        let inner = RectF::new(r.x + 1.4, r.y + 1.4, r.w - 2.8, r.h - 2.8);
        let ir = (radius - 1.4).max(0.0);
        stroke_round_rect(
            ctx,
            inner,
            ir,
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: (if th.night { 0.085 } else { 0.42 }) * ga,
            },
            0.85,
        );
    }
    // Cursor-tracking pure-white specular rim highlight (no chromatic tinting)
    if specular_rim && r.w > 24.0 && r.h > 24.0 {
        let near_x = cursor_local.0.clamp(r.x - 40.0, r.x + r.w + 40.0);
        let near_y = cursor_local.1.clamp(r.y - 40.0, r.y + r.h + 40.0);
        let dist = ((cursor_local.0 - near_x.clamp(r.x, r.x + r.w)).powi(2)
            + (cursor_local.1 - near_y.clamp(r.y, r.y + r.h)).powi(2))
        .sqrt();
        let prox = saturate(1.0 - dist / 180.0);
        if prox > 0.05 {
            let rad_c = D2D_POINT_2F { x: near_x, y: near_y };
            let span = (r.w.min(r.h) * 0.55).max(40.0);
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.46 * prox * ga } },
                D2D1_GRADIENT_STOP { position: 0.5, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 * prox * ga } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
            ];
            let _ = factory;
            unsafe {
                if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: rad_c,
                        gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        radiusX: span,
                        radiusY: span,
                    };
                    if let Ok(br) = ctx.CreateRadialGradientBrush(&props, None, &col) {
                        ctx.DrawRoundedRectangle(&r.rounded(radius), &br, 1.35, None);
                    }
                }
            }
        }
    }
}

/// Crisp vector 4-point concave sparkle star (zero font glyph dependency).
pub fn fill_sparkle_star4(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r_outer: f32,
    r_inner: f32,
    col: D2D1_COLOR_F,
) {
    if r_outer <= 0.4 || col.a <= 0.002 {
        return;
    }
    let diag = r_inner * std::f32::consts::FRAC_1_SQRT_2;
    let pts = [
        D2D_POINT_2F { x: cx, y: cy - r_outer },
        D2D_POINT_2F { x: cx + diag, y: cy - diag },
        D2D_POINT_2F { x: cx + r_outer, y: cy },
        D2D_POINT_2F { x: cx + diag, y: cy + diag },
        D2D_POINT_2F { x: cx, y: cy + r_outer },
        D2D_POINT_2F { x: cx - diag, y: cy + diag },
        D2D_POINT_2F { x: cx - r_outer, y: cy },
        D2D_POINT_2F { x: cx - diag, y: cy - diag },
    ];
    unsafe {
        if let (Ok(geom), Ok(br)) = (
            factory.CreatePathGeometry(),
            ctx.CreateSolidColorBrush(&col, None),
        ) {
            if let Ok(sink) = geom.Open() {
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                ctx.FillGeometry(&geom, &br, None);
            }
        }
    }
}

/// High-FPS "Eclipse Telemetry Core" resident memory dashboard combining a
/// 270-degree orbital glass arc dial (25 radial ticks, counter-orbiting micro
/// sparks, 35 MB threshold pin) with a live 48-sample flowing waveform well
/// and pulsing radar beacon. Designed for 60/120/144fps VSync smoothness across
/// High-FPS "Celestial Armillary" (3D-projected astrolabe) & live telemetry
/// dashboard combining three Z-sorted tilted 3D orbital rings, counter-rotating
/// 48-tick horological vernier bezel, lunar eclipse corona, dynamic constellation
/// tethers, click/syzygy shockwaves, orbital spark pool, 270-degree RAM gauge,
/// and a zero-alloc 48-sample waveform oscilloscope. Zero chromatic refraction.
#[allow(clippy::too_many_arguments)]
pub fn draw_memory_telemetry_panel(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt_sec: &IDWriteTextFormat,
    fmt_hero: &IDWriteTextFormat,
    fmt_sm: &IDWriteTextFormat,
    fmt_xs: &IDWriteTextFormat,
    card: RectF,
    card_radius: f32,
    astrolabe: &AstrolabeRig,
    display_mb: f32,
    history: &[f32],
    lat_us: u32,
    online: bool,
    en: bool,
    phase: f32,
    th: &PanelTheme,
    ga: f32,
    s: f32,
) {
    let rt: &ID2D1RenderTarget = ctx;
    let light = !th.night;
    let mem_ok = !online || display_mb <= 35.0;
    let primary_col = if !online {
        th.ink3
    } else if mem_ok {
        if light {
            D2D1_COLOR_F { r: 0.690, g: 0.110, b: 0.220, a: 1.0 }
        } else {
            th.accent_a
        }
    } else {
        th.danger
    };
    let secondary_col = if !online {
        th.ink3
    } else if mem_ok {
        lerp_color(th.accent_a, th.gold, if light { 0.35 } else { 0.28 })
    } else {
        th.accent_b
    };
    let gold_col = if !online {
        th.ink3
    } else if light {
        D2D1_COLOR_F { r: 0.596, g: 0.400, b: 0.102, a: 1.0 }
    } else {
        th.gold
    };
    let silver_col = if light {
        D2D1_COLOR_F { r: 0.212, g: 0.149, b: 0.110, a: 1.0 }
    } else {
        D2D1_COLOR_F { r: 0.973, g: 0.957, b: 0.980, a: 1.0 }
    };
    let pin_col = if light {
        D2D1_COLOR_F { r: 0.541, g: 0.361, b: 0.078, a: 0.96 * ga }
    } else {
        fade(th.gold, 0.96 * ga)
    };

    // ---------------------------------------------------------------- Left: 3D Celestial Armillary ("浑天星轨仪")
    let dial_w = 178.0 * s;
    let dial_cx = card.x + 14.0 * s + dial_w * 0.5;
    let dial_cy = card.y + card.h * 0.5;
    let r_outer = 66.0 * s;
    let r_disc = 59.0 * s;
    let r_arc = 49.0 * s;
    let r_inner = 36.0 * s;

    let draw_arc = |rad: f32, a0: f32, a1: f32, width: f32, col: D2D1_COLOR_F| unsafe {
        if a1 <= a0 + 0.004 || col.a <= 0.002 {
            return;
        }
        let segs = (((a1 - a0) * 18.0).ceil() as usize).clamp(8, 72);
        let base_factory: &ID2D1Factory = factory;
        let (Ok(geom), Ok(abr), Ok(ss)) = (
            factory.CreatePathGeometry(),
            ctx.CreateSolidColorBrush(&col, None),
            base_factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            ),
        ) else {
            return;
        };
        if let Ok(sink) = geom.Open() {
            let p0 = D2D_POINT_2F {
                x: dial_cx + a0.cos() * rad,
                y: dial_cy + a0.sin() * rad,
            };
            sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
            for i in 1..=segs {
                let t = i as f32 / segs as f32;
                let ang = a0 + (a1 - a0) * t;
                sink.AddLine(D2D_POINT_2F {
                    x: dial_cx + ang.cos() * rad,
                    y: dial_cy + ang.sin() * rad,
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                ctx.DrawGeometry(&geom, &abr, width, &ss);
            }
        }
    };

    // Stack-allocated 3D orbit buffers (zero heap allocations per frame)
    const RING_SEGS: usize = 56;
    const RING_PTS: usize = RING_SEGS + 1;
    let mut ring_pts = [[(0.0_f32, 0.0_f32, 0.0_f32); RING_PTS]; 3];
    let mut sat_pts = [(0.0_f32, 0.0_f32, 0.0_f32); 6];
    let mut sat_is_gold = [false; 6];
    let gx = astrolabe.gimbal_x.x;
    let gy = astrolabe.gimbal_y.x;
    let tau = std::f32::consts::TAU;
    for (oi, orb) in astrolabe.orbits.iter().enumerate() {
        let unfold = ease_rise(((astrolabe.ignition - 0.08 * oi as f32) / 0.72).clamp(0.0, 1.0));
        for k in 0..RING_PTS {
            let theta = tau * (k as f32 / RING_SEGS as f32);
            ring_pts[oi][k] = orb.project_point(theta, gx, gy, unfold, r_outer);
        }
        sat_pts[oi * 2] = orb.project_point(orb.sat_angle, gx, gy, unfold, r_outer);
        sat_pts[oi * 2 + 1] =
            orb.project_point(orb.sat_angle + orb.sat2_offset, gx, gy, unfold, r_outer);
        sat_is_gold[oi * 2] = orb.is_gold;
        sat_is_gold[oi * 2 + 1] = oi == 0;
    }

    let orbit_color = |oi: usize| -> D2D1_COLOR_F {
        match oi {
            0 => gold_col,
            1 => primary_col,
            _ => if light { lerp_color(gold_col, silver_col, 0.45) } else { silver_col },
        }
    };

    // Clip entire 3D Armillary inside rounded card bounds
    let mut clip_pushed = false;
    let mut layer_params: Option<D2D1_LAYER_PARAMETERS> = None;
    unsafe {
        if let (Ok(clip_g), Ok(layer)) = (
            factory.CreateRoundedRectangleGeometry(&card.rounded(card_radius)),
            ctx.CreateLayer(None),
        ) {
            let lp = D2D1_LAYER_PARAMETERS {
                contentBounds: card.to_d2d(),
                geometricMask: ManuallyDrop::new(clip_g.cast::<ID2D1Geometry>().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);
            layer_params = Some(lp);
            clip_pushed = true;
        }
    }

    // Single reused solid brush for all hot loops (ticks, 3D segments, tethers, sparks)
    let brush = unsafe { ctx.CreateSolidColorBrush(&fade(th.hair, ga), None) }.ok();

    let draw_orbit_hemisphere = |front: bool| {
        let Some(ref br) = brush else { return; };
        let ign_fade = ease_rise((astrolabe.ignition / 0.55).clamp(0.0, 1.0));
        for oi in 0..3 {
            let base_c = orbit_color(oi);
            let hover_boost = 1.0 + 0.22 * astrolabe.hover_energy;
            let pts = &ring_pts[oi];
            for k in 0..RING_SEGS {
                let p0 = pts[k];
                let p1 = pts[k + 1];
                let mz = (p0.2 + p1.2) * 0.5;
                if (mz >= 0.0) != front {
                    continue;
                }
                let depth_t = ((mz + 1.2) / 2.4).clamp(0.0, 1.0);
                let (alpha, width) = if front {
                    let a = (0.68 + 0.30 * depth_t) * hover_boost * ign_fade * ga;
                    let w = (1.25 + (if oi == 0 { 0.80 } else if oi == 1 { 0.62 } else { 0.40 }) * depth_t) * s;
                    (a.min(0.98), w)
                } else {
                    let a = (0.20 + 0.24 * depth_t) * ign_fade * ga;
                    let w = (0.85 + 0.40 * depth_t) * s;
                    (a, w)
                };
                unsafe {
                    br.SetColor(&fade(base_c, alpha));
                    ctx.DrawLine(
                        D2D_POINT_2F { x: dial_cx + p0.0, y: dial_cy + p0.1 },
                        D2D_POINT_2F { x: dial_cx + p1.0, y: dial_cy + p1.1 },
                        br,
                        width,
                        None,
                    );
                    if front && oi < 2 {
                        let hilite = if light {
                            fade(D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.88, a: 1.0 }, 0.34 * depth_t * ign_fade * ga)
                        } else {
                            fade(D2D1_COLOR_F { r: 1.0, g: 0.99, b: 1.0, a: 1.0 }, 0.42 * depth_t * ign_fade * ga)
                        };
                        br.SetColor(&hilite);
                        ctx.DrawLine(
                            D2D_POINT_2F { x: dial_cx + p0.0, y: dial_cy + p0.1 },
                            D2D_POINT_2F { x: dial_cx + p1.0, y: dial_cy + p1.1 },
                            br,
                            (width * 0.34).max(0.5),
                            None,
                        );
                    }
                }
            }

            // Ecliptic vernier pips on Orbit 0 (every 7th point)
            if oi == 0 {
                for k in (0..RING_SEGS).step_by(7) {
                    let p = pts[k];
                    if (p.2 >= 0.0) != front {
                        continue;
                    }
                    let rad_pip = if front { 1.9 * s } else { 1.2 * s };
                    let pip_a = if front { 0.90 } else { 0.34 } * ign_fade * ga;
                    unsafe {
                        br.SetColor(&fade(gold_col, pip_a));
                        ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: dial_cx + p.0, y: dial_cy + p.1 },
                                radiusX: rad_pip,
                                radiusY: rad_pip,
                            },
                            br,
                        );
                    }
                }
            }

            // 10-segment tapered feathered comet tails behind primary & companion satellites
            let orb = &astrolabe.orbits[oi];
            let unfold = ease_rise(((astrolabe.ignition - 0.08 * oi as f32) / 0.72).clamp(0.0, 1.0));
            let dir = orb.sat_speed.signum();
            let tail_span = if oi == 0 { 1.38 } else if oi == 1 { 1.18 } else { 0.95 };
            for sat_sub in 0..2 {
                let base_ang = if sat_sub == 0 { orb.sat_angle } else { orb.sat_angle + orb.sat2_offset };
                let tail_col = if sat_sub == 0 { base_c } else { secondary_col };
                let mut prev = orb.project_point(base_ang, gx, gy, unfold, r_outer);
                for seg in 1..=10 {
                    let t = seg as f32 / 10.0;
                    let ang = base_ang - dir * tail_span * t;
                    let cur = orb.project_point(ang, gx, gy, unfold, r_outer);
                    let mz = (prev.2 + cur.2) * 0.5;
                    if (mz >= 0.0) == front {
                        let fade_k = (1.0 - t) * (1.0 - t);
                        let a = (if front { 0.88 } else { 0.34 }) * fade_k * ign_fade * ga;
                        let w = (if front { 2.6 } else { 1.5 }) * (0.35 + 0.65 * (1.0 - t)) * s;
                        if a > 0.008 {
                            unsafe {
                                br.SetColor(&fade(tail_col, a));
                                ctx.DrawLine(
                                    D2D_POINT_2F { x: dial_cx + prev.0, y: dial_cy + prev.1 },
                                    D2D_POINT_2F { x: dial_cx + cur.0, y: dial_cy + cur.1 },
                                    br,
                                    w,
                                    None,
                                );
                            }
                        }
                    }
                    prev = cur;
                }
            }
        }
    };

    let draw_satellites_hemisphere = |front: bool| {
        let Some(ref br) = brush else { return; };
        let ign_fade = ease_rise((astrolabe.ignition / 0.6).clamp(0.0, 1.0));
        for si in 0..6 {
            let p = sat_pts[si];
            if (p.2 >= 0.0) != front {
                continue;
            }
            let sx = dial_cx + p.0;
            let sy = dial_cy + p.1;
            let is_primary = si % 2 == 0;
            let oi = si / 2;
            let col = if sat_is_gold[si] { gold_col } else { orbit_color(oi) };
            if !front {
                unsafe {
                    br.SetColor(&fade(col, 0.34 * ign_fade * ga));
                    let rr = (if is_primary { 2.4 } else { 1.6 }) * s;
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx, y: sy },
                            radiusX: rr,
                            radiusY: rr,
                        },
                        br,
                    );
                }
                continue;
            }

            if oi == 0 && is_primary {
                // Miniature glowing Crescent Moon (outer filled disc + offset eclipse cutout)
                let mr = 4.6 * s;
                soft_blob(ctx, (sx, sy), 11.0 * s, fade(gold_col, 0.42 * ign_fade * ga), 6);
                unsafe {
                    br.SetColor(&fade(gold_col, 0.98 * ign_fade * ga));
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx, y: sy },
                            radiusX: mr,
                            radiusY: mr,
                        },
                        br,
                    );
                    let cut_col = if light {
                        D2D1_COLOR_F { r: 0.96, g: 0.93, b: 0.88, a: 0.96 * ign_fade * ga }
                    } else {
                        D2D1_COLOR_F { r: 0.06, g: 0.03, b: 0.06, a: 0.95 * ign_fade * ga }
                    };
                    br.SetColor(&cut_col);
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx + mr * 0.42, y: sy - mr * 0.24 },
                            radiusX: mr * 0.82,
                            radiusY: mr * 0.82,
                        },
                        br,
                    );
                }
            } else if oi == 1 && is_primary {
                // Razor-sharp 4-point concave Sparkle Star + white specular core
                soft_blob(ctx, (sx, sy), 9.5 * s, fade(primary_col, 0.42 * ign_fade * ga), 5);
                fill_sparkle_star4(
                    factory,
                    ctx,
                    sx,
                    sy,
                    6.0 * s,
                    1.65 * s,
                    fade(primary_col, 0.96 * ign_fade * ga),
                );
                fill_sparkle_star4(
                    factory,
                    ctx,
                    sx,
                    sy,
                    3.2 * s,
                    0.9 * s,
                    D2D1_COLOR_F { r: 1.0, g: 0.98, b: 0.99, a: (if light { 0.72 } else { 0.96 }) * ign_fade * ga },
                );
            } else {
                // Crisp pearl/gold starlight bead
                let rr = (if is_primary { 2.8 } else { 2.0 }) * s;
                soft_blob(ctx, (sx, sy), rr * 3.1, fade(col, 0.36 * ign_fade * ga), 5);
                unsafe {
                    br.SetColor(&fade(col, 0.94 * ign_fade * ga));
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx, y: sy },
                            radiusX: rr,
                            radiusY: rr,
                        },
                        br,
                    );
                    br.SetColor(&D2D1_COLOR_F {
                        r: 1.0,
                        g: 0.99,
                        b: 1.0,
                        a: (if light { 0.65 } else { 0.95 }) * ign_fade * ga,
                    });
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx, y: sy },
                            radiusX: rr * 0.46,
                            radiusY: rr * 0.46,
                        },
                        br,
                    );
                }
            }
        }
    };

    // LAYER 1: Ambient Nebula
    soft_blob(
        ctx,
        (dial_cx, dial_cy),
        r_outer * 1.40,
        fade(primary_col, if online { if light { 0.14 } else { 0.24 } } else { 0.05 } * ga),
        10,
    );
    soft_blob(
        ctx,
        (dial_cx + 22.0 * s, dial_cy - 18.0 * s),
        r_outer * 0.96,
        fade(gold_col, if online { if light { 0.10 } else { 0.16 } } else { 0.03 } * ga),
        8,
    );

    // LAYER 2: Back Hemisphere 3D Tilted Armillary Orbits (z < 0.0)
    draw_orbit_hemisphere(false);
    draw_satellites_hemisphere(false);

    // LAYER 3: Counter-Rotating Horological Vernier Rete & Eclipse Telemetry Core
    if let Some(ref br) = brush {
        // Outer watchmaker bezel ring + 48 cascading rotating ticks
        unsafe {
            br.SetColor(&fade(if light { silver_col } else { th.hair }, if light { 0.24 } else { 0.92 } * ga));
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                    radiusX: r_outer,
                    radiusY: r_outer,
                },
                br,
                1.0,
                None,
            );
        }
        for i in 0..48 {
            let reveal_t = ((astrolabe.ignition * 1.18) - i as f32 / 48.0).clamp(0.0, 1.0);
            if reveal_t <= 0.01 {
                continue;
            }
            let ang = astrolabe.outer_vernier_angle + tau * (i as f32 / 48.0);
            let is_major = i % 12 == 0;
            let is_med = !is_major && i % 4 == 0;
            let len = if is_major { 6.2 } else if is_med { 4.2 } else { 2.4 } * s * reveal_t;
            let r1 = r_outer + 0.5 * s;
            let r0 = r1 - len;
            let tcol = if is_major {
                fade(gold_col, (if light { 0.78 } else { 0.85 }) * reveal_t * ga)
            } else if light {
                fade(silver_col, (if is_med { 0.42 } else { 0.22 }) * reveal_t * ga)
            } else {
                fade(silver_col, (if is_med { 0.36 } else { 0.16 }) * reveal_t * ga)
            };
            unsafe {
                br.SetColor(&tcol);
                let (sa, ca) = ang.sin_cos();
                ctx.DrawLine(
                    D2D_POINT_2F { x: dial_cx + ca * r0, y: dial_cy + sa * r0 },
                    D2D_POINT_2F { x: dial_cx + ca * r1, y: dial_cy + sa * r1 },
                    br,
                    if is_major { 1.35 } else if is_med { 1.0 } else { 0.7 },
                    None,
                );
            }
        }
        // 4 cardinal diamond vernier pointers
        let dp_r = r_outer + 3.5 * s;
        let dp_sz = 3.0 * s;
        unsafe {
            br.SetColor(&fade(gold_col, (if light { 0.88 } else { 0.92 }) * ga));
            for c in 0..4 {
                let ang = astrolabe.outer_vernier_angle + c as f32 * (PI * 0.5);
                let (sa, ca) = ang.sin_cos();
                let cx = dial_cx + ca * dp_r;
                let cy = dial_cy + sa * dp_r;
                let tx = -sa;
                let ty = ca;
                if let Ok(dg) = factory.CreatePathGeometry() {
                    if let Ok(sink) = dg.Open() {
                        sink.BeginFigure(D2D_POINT_2F { x: cx + ca * dp_sz, y: cy + sa * dp_sz }, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLine(D2D_POINT_2F { x: cx + tx * (dp_sz * 0.58), y: cy + ty * (dp_sz * 0.58) });
                        sink.AddLine(D2D_POINT_2F { x: cx - ca * dp_sz, y: cy - sa * dp_sz });
                        sink.AddLine(D2D_POINT_2F { x: cx - tx * (dp_sz * 0.58), y: cy - ty * (dp_sz * 0.58) });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        if sink.Close().is_ok() {
                            ctx.FillGeometry(&dg, br, None);
                        }
                    }
                }
            }
        }
    }

    // Recessed eclipse disc
    let disc_stops = if light {
        [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 0.99, b: 0.96, a: 0.95 * ga } },
            D2D1_GRADIENT_STOP { position: 0.72, color: D2D1_COLOR_F { r: 0.93, g: 0.89, b: 0.83, a: 0.82 * ga } },
            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.84, g: 0.77, b: 0.69, a: 0.58 * ga } },
        ]
    } else {
        [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.11, g: 0.07, b: 0.10, a: 0.82 * ga } },
            D2D1_GRADIENT_STOP { position: 0.72, color: D2D1_COLOR_F { r: 0.035, g: 0.025, b: 0.045, a: 0.88 * ga } },
            D2D1_GRADIENT_STOP { position: 1.0, color: fade(primary_col, if online { 0.22 * ga } else { 0.05 * ga }) },
        ]
    };
    unsafe {
        if let Ok(col) = rt.CreateGradientStopCollection(&disc_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: -r_disc * 0.22 },
                radiusX: r_disc,
                radiusY: r_disc,
            };
            if let Ok(rbr) = ctx.CreateRadialGradientBrush(&props, None, &col) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                        radiusX: r_disc,
                        radiusY: r_disc,
                    },
                    &rbr,
                );
            }
        }
    }

    // Rotating asymmetric Lunar Eclipse Corona along r_disc - 1.5 * s
    let ca0 = astrolabe.inner_corona_angle;
    draw_arc(
        r_disc - 1.5 * s,
        ca0,
        ca0 + 1.85,
        2.0 * s,
        fade(gold_col, if online { if light { 0.56 } else { 0.68 } } else { 0.18 } * ga),
    );
    draw_arc(
        r_disc - 1.5 * s,
        ca0 + 0.35,
        ca0 + 1.25,
        1.1 * s,
        fade(if light { primary_col } else { silver_col }, if online { 0.72 } else { 0.20 } * ga),
    );
    draw_arc(
        r_disc - 1.5 * s,
        ca0 + PI + 0.25,
        ca0 + PI + 1.10,
        1.4 * s,
        fade(primary_col, if online { if light { 0.42 } else { 0.52 } } else { 0.14 } * ga),
    );

    // 270-degree RAM telemetry gauge
    let start_ang = 135.0_f32.to_radians();
    let total_sweep = 270.0_f32.to_radians();
    let track_col = if light {
        D2D1_COLOR_F { r: 0.24, g: 0.18, b: 0.14, a: 0.15 * ga }
    } else {
        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.11 * ga }
    };
    draw_arc(r_arc, start_ang, start_ang + total_sweep, 7.0 * s, track_col);

    if let Some(ref br) = brush {
        for i in 0..=24 {
            let frac = i as f32 / 24.0;
            let ang = start_ang + total_sweep * frac;
            let is_redline = i == 17;
            let is_major = i % 6 == 0 || is_redline;
            let r0 = r_arc + 4.5 * s;
            let r1 = r_arc + (if is_redline { 8.8 } else if is_major { 7.5 } else { 6.2 }) * s;
            let tcol = if is_redline {
                pin_col
            } else if light {
                D2D1_COLOR_F { r: 0.28, g: 0.22, b: 0.18, a: (if is_major { 0.46 } else { 0.20 }) * ga }
            } else {
                D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.98, a: (if is_major { 0.40 } else { 0.16 }) * ga }
            };
            unsafe {
                br.SetColor(&tcol);
                let (sa, ca) = ang.sin_cos();
                ctx.DrawLine(
                    D2D_POINT_2F { x: dial_cx + ca * r0, y: dial_cy + sa * r0 },
                    D2D_POINT_2F { x: dial_cx + ca * r1, y: dial_cy + sa * r1 },
                    br,
                    if is_redline { 1.8 } else if is_major { 1.1 } else { 0.7 },
                    None,
                );
            }
        }
    }

    let ratio = if online {
        (display_mb / 50.0).clamp(0.03, 1.0)
    } else {
        0.03
    };
    let reveal_k = astrolabe.ring_reveal.x.clamp(0.0, 1.05);
    let end_ang = start_ang + total_sweep * (ratio * reveal_k).clamp(0.01, 1.0);
    if online {
        let pulse = 0.86 + 0.14 * (phase * 2.4).sin();
        draw_arc(r_arc, start_ang, end_ang, 13.5 * s, fade(primary_col, 0.15 * pulse * ga));
        draw_arc(r_arc, start_ang, end_ang, 8.8 * s, fade(primary_col, 0.34 * pulse * ga));
        draw_arc(r_arc, start_ang, end_ang, 5.8 * s, fade(secondary_col, 0.96 * ga));
        draw_arc(r_arc, start_ang, end_ang, 2.0 * s, D2D1_COLOR_F { r: 1.0, g: 0.98, b: 0.98, a: 0.68 * ga });

        let tx = dial_cx + end_ang.cos() * r_arc;
        let ty = dial_cy + end_ang.sin() * r_arc;
        soft_blob(ctx, (tx, ty), 9.5 * s * pulse, fade(secondary_col, 0.48 * ga), 6);
        if let Some(ref br) = brush {
            unsafe {
                br.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.96 * ga });
                ctx.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: tx, y: ty }, radiusX: 2.5 * s, radiusY: 2.5 * s }, br);
            }
        }
    }

    // Inner eclipse aperture backing so centered percentage readout stays razor-sharp
    if let Some(ref br) = brush {
        unsafe {
            br.SetColor(&if light {
                D2D1_COLOR_F { r: 0.99, g: 0.97, b: 0.94, a: 0.88 * ga }
            } else {
                D2D1_COLOR_F { r: 0.04, g: 0.025, b: 0.045, a: 0.84 * ga }
            });
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                    radiusX: r_inner,
                    radiusY: r_inner,
                },
                br,
            );
            br.SetColor(&fade(if light { gold_col } else { th.hair }, if light { 0.34 } else { 0.95 } * ga));
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                    radiusX: r_inner,
                    radiusY: r_inner,
                },
                br,
                0.9,
                None,
            );
            // 4 ultra-fine rotating mechanical astrolabe reticle spokes in annular band
            br.SetColor(&fade(silver_col, if light { 0.18 } else { 0.14 } * ga));
            for c in 0..4 {
                let ang = -astrolabe.outer_vernier_angle * 0.6 + c as f32 * (PI * 0.5);
                let (sa, ca) = ang.sin_cos();
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: dial_cx + ca * (r_inner + 2.0 * s),
                        y: dial_cy + sa * (r_inner + 2.0 * s),
                    },
                    D2D_POINT_2F {
                        x: dial_cx + ca * (r_disc - 3.0 * s),
                        y: dial_cy + sa * (r_disc - 3.0 * s),
                    },
                    br,
                    0.7 * s,
                    None,
                );
            }
        }
    }
    // Rotating gold notch arc hugging inner aperture ring
    let notch_a = astrolabe.inner_corona_angle + PI;
    draw_arc(
        r_inner,
        notch_a,
        notch_a + 0.55,
        1.2 * s,
        fade(gold_col, if online { if light { 0.72 } else { 0.80 } } else { 0.22 } * ga),
    );

    // LAYER 4: Dynamic Star-Constellation Lattice between all 6 satellites
    if let Some(ref br) = brush {
        let tether_r = (58.0 + 18.0 * astrolabe.hover_energy) * s;
        let ign_fade = ease_rise((astrolabe.ignition / 0.7).clamp(0.0, 1.0));
        let tether_col = if light { gold_col } else { lerp_color(gold_col, silver_col, 0.35) };
        for a in 0..6 {
            for b in (a + 1)..6 {
                let pa = sat_pts[a];
                let pb = sat_pts[b];
                let dx = pb.0 - pa.0;
                let dy = pb.1 - pa.1;
                let d = dx.hypot(dy);
                if d < tether_r && d > 4.0 * s {
                    let k = (1.0 - d / tether_r).powi(2);
                    let alpha = k * (if light { 0.44 } else { 0.36 }) * ign_fade * ga;
                    if alpha > 0.01 {
                        unsafe {
                            br.SetColor(&fade(tether_col, alpha));
                            ctx.DrawLine(
                                D2D_POINT_2F { x: dial_cx + pa.0, y: dial_cy + pa.1 },
                                D2D_POINT_2F { x: dial_cx + pb.0, y: dial_cy + pb.1 },
                                br,
                                0.75 * s,
                                None,
                            );
                            if d < tether_r * 0.65 {
                                let mx = dial_cx + (pa.0 + pb.0) * 0.5;
                                let my = dial_cy + (pa.1 + pb.1) * 0.5;
                                br.SetColor(&fade(gold_col, alpha * 1.45));
                                ctx.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: mx, y: my },
                                        radiusX: 1.35 * s,
                                        radiusY: 1.35 * s,
                                    },
                                    br,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // LAYER 5: Front Hemisphere 3D Tilted Armillary Orbits (z >= 0.0) & Luminous Satellites
    draw_orbit_hemisphere(true);
    draw_satellites_hemisphere(true);

    // Expanding shockwave pulse rings burst cleanly above bezel edge
    if let Some(ref br) = brush {
        for &pt in &astrolabe.pulse_rings {
            if !(0.0..=1.0).contains(&pt) {
                continue;
            }
            let r_pulse = r_outer * 0.82 + pt * (r_outer * 0.74);
            let p_alpha = (1.0 - pt).powi(2) * (if light { 0.72 } else { 0.78 }) * ga;
            let echo_r = r_pulse * 0.86;
            unsafe {
                br.SetColor(&fade(gold_col, p_alpha));
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                        radiusX: r_pulse,
                        radiusY: r_pulse,
                    },
                    br,
                    1.75 * s,
                    None,
                );
                br.SetColor(&fade(primary_col, p_alpha * 0.62));
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: dial_cx, y: dial_cy },
                        radiusX: echo_r,
                        radiusY: echo_r,
                    },
                    br,
                    1.1 * s,
                    None,
                );
                br.SetColor(&fade(gold_col, p_alpha * 0.94));
                for c in 0..4 {
                    let ang = astrolabe.outer_vernier_angle * 0.5 + c as f32 * (PI * 0.5);
                    let (sa, ca) = ang.sin_cos();
                    ctx.DrawLine(
                        D2D_POINT_2F { x: dial_cx + ca * (r_pulse - 4.0 * s), y: dial_cy + sa * (r_pulse - 4.0 * s) },
                        D2D_POINT_2F { x: dial_cx + ca * (r_pulse + 4.0 * s), y: dial_cy + sa * (r_pulse + 4.0 * s) },
                        br,
                        1.45 * s,
                        None,
                    );
                }
            }
        }
    }

    // Center telemetry readout rendered cleanly above Layer 5 so digits stay 100% unobstructed
    let pct_str = if online {
        format!("{}%", ((display_mb / 35.0) * 100.0).round().clamp(1.0, 999.0) as u32)
    } else {
        "--".to_owned()
    };
    draw_text_centered(
        ctx,
        dwrite,
        fmt_sm,
        &pct_str,
        RectF::new(dial_cx - 34.0 * s, dial_cy - 17.0 * s, 68.0 * s, 24.0 * s),
        fade(th.ink, ga),
    );
    draw_text_centered(
        ctx,
        dwrite,
        fmt_xs,
        tr_lbl(en, "红线占比", "OF 35M"),
        RectF::new(dial_cx - 36.0 * s, dial_cy + 5.0 * s, 72.0 * s, 15.0 * s),
        fade(th.ink3, ga),
    );

    // Crisp 35M threshold micro-pill badge outside bezel pin
    let mark_a = start_ang + total_sweep * (35.0 / 50.0);
    let badge_35 = RectF::new(
        dial_cx + mark_a.cos() * (r_outer + 15.0 * s) - 11.0 * s,
        dial_cy + mark_a.sin() * (r_outer - 5.0 * s) - 8.0 * s,
        30.0 * s,
        14.0 * s,
    );
    let badge_35_bg = if light {
        D2D1_COLOR_F { r: 1.0, g: 0.988, b: 0.965, a: 0.92 * ga }
    } else {
        D2D1_COLOR_F { r: 0.063, g: 0.031, b: 0.047, a: 0.88 * ga }
    };
    fill_round_rect(ctx, badge_35, 5.0 * s, badge_35_bg);
    stroke_round_rect(ctx, badge_35, 5.0 * s, fade(pin_col, 0.55), 0.8);
    draw_text_centered(ctx, dwrite, fmt_xs, "35M", badge_35, pin_col);

    // LAYER 6: Tangential Orbital Spark Pool
    if let Some(ref br) = brush {
        for sp in &astrolabe.sparks {
            if !sp.active {
                continue;
            }
            let t = (sp.age / sp.life.max(0.01)).clamp(0.0, 1.0);
            let a = (1.0 - t) * (1.0 - t) * (if light { 0.85 } else { 0.94 }) * ga;
            if a <= 0.01 {
                continue;
            }
            let r_now = sp.radius * r_outer;
            let sx = dial_cx + sp.angle.cos() * r_now;
            let sy = dial_cy + sp.angle.sin() * r_now;
            let prev_ang = sp.angle - sp.v_angle * 0.045;
            let prev_r = (sp.radius - sp.v_radius * 0.025).max(0.1) * r_outer;
            let px = dial_cx + prev_ang.cos() * prev_r;
            let py = dial_cy + prev_ang.sin() * prev_r;
            unsafe {
                br.SetColor(&fade(gold_col, a * 0.72));
                ctx.DrawLine(
                    D2D_POINT_2F { x: px, y: py },
                    D2D_POINT_2F { x: sx, y: sy },
                    br,
                    (sp.size * 0.75).max(0.8) * s,
                    None,
                );
                br.SetColor(&if light {
                    fade(primary_col, a)
                } else {
                    D2D1_COLOR_F { r: 1.0, g: 0.97, b: 0.92, a }
                });
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: sx, y: sy },
                        radiusX: (sp.size * 0.72).max(0.9) * s,
                        radiusY: (sp.size * 0.72).max(0.9) * s,
                    },
                    br,
                );
            }
        }
    }

    if clip_pushed {
        unsafe {
            ctx.PopLayer();
            if let Some(mut lp) = layer_params {
                ManuallyDrop::drop(&mut lp.geometricMask);
                ManuallyDrop::drop(&mut lp.opacityBrush);
            }
        }
    }

    // ---------------------------------------------------------------- LAYER 7: Right Hero Readout + Zero-Alloc Live Waveform Oscilloscope
    let info_x = card.x + 14.0 * s + dial_w + 16.0 * s;
    let info_w = (card.x + card.w - info_x - 16.0 * s).max(150.0 * s);

    draw_text(
        ctx,
        dwrite,
        fmt_sec,
        tr_lbl(en, "常驻内存", "Resident RAM"),
        (info_x, card.y + 16.0 * s),
        info_w * 0.55,
        18.0 * s,
        fade(th.ink2, ga),
    );

    let badge_w = if en { 134.0 } else { 114.0 } * s;
    let br_badge = RectF::new(info_x + info_w - badge_w, card.y + 15.0 * s, badge_w, 20.0 * s);
    fill_round_rect(ctx, br_badge, 10.0 * s, fade(if online && mem_ok { th.success_bg } else { th.danger_bg }, ga));
    draw_text_centered(
        ctx,
        dwrite,
        fmt_xs,
        if !online {
            tr_lbl(en, "守护离线", "Daemon Offline")
        } else if mem_ok {
            tr_lbl(en, "✓ 低于 35MB", "✓ Under 35MB")
        } else {
            tr_lbl(en, "⚠ 内存偏高", "⚠ High RAM")
        },
        br_badge,
        fade(if online && mem_ok { th.success } else { th.danger }, ga),
    );

    let num = if online { format!("{display_mb:.1} MB") } else { "-- MB".to_owned() };
    draw_text(ctx, dwrite, fmt_hero, &num, (info_x, card.y + 37.0 * s), info_w * 0.68, 42.0 * s, fade(th.ink, ga));
    let lat_w = 72.0 * s;
    let lat_r = RectF::new(info_x + info_w - lat_w, card.y + 49.0 * s, lat_w, 22.0 * s);
    fill_round_rect(ctx, lat_r, 6.0 * s, fade(th.chip_bg, ga));
    stroke_round_rect(ctx, lat_r, 6.0 * s, fade(th.hair, ga), 0.9);
    draw_text_centered(ctx, dwrite, fmt_xs, &format!("{lat_us} us"), lat_r, fade(th.ink2, ga));

    let wave_r = RectF::new(info_x, card.y + 88.0 * s, info_w, 70.0 * s);
    let well_bg = if light {
        D2D1_COLOR_F { r: 0.94, g: 0.91, b: 0.86, a: 0.72 * ga }
    } else {
        D2D1_COLOR_F { r: 0.03, g: 0.02, b: 0.04, a: 0.56 * ga }
    };
    fill_round_rect(ctx, wave_r, 10.0 * s, well_bg);
    stroke_round_rect(ctx, wave_r, 10.0 * s, fade(th.hair, ga), 0.9);

    let pad_wx = 8.0 * s;
    let pad_wy = 8.0 * s;
    let plot_x = wave_r.x + pad_wx;
    let plot_w = (wave_r.w - pad_wx * 2.0).max(20.0);
    let plot_y = wave_r.y + pad_wy;
    let plot_h = (wave_r.h - pad_wy * 2.0).max(16.0);
    let max_mb = 50.0_f32;
    let y_35 = plot_y + plot_h * (1.0 - 35.0 / max_mb);
    if let Some(ref br) = brush {
        unsafe {
            br.SetColor(&fade(th.hair, 0.55 * ga));
            for f in [0.25_f32, 0.5, 0.75] {
                let gy = plot_y + plot_h * f;
                ctx.DrawLine(D2D_POINT_2F { x: plot_x, y: gy }, D2D_POINT_2F { x: plot_x + plot_w, y: gy }, br, 0.6, None);
            }
            br.SetColor(&fade(pin_col, 0.65));
            ctx.DrawLine(
                D2D_POINT_2F { x: plot_x, y: y_35 },
                D2D_POINT_2F { x: plot_x + plot_w, y: y_35 },
                br,
                1.0,
                None,
            );
        }
    }

    let n = history.len().clamp(2, 48);
    let mut pts = [D2D_POINT_2F::default(); 48];
    for (i, pt) in pts.iter_mut().enumerate().take(n) {
        let t = i as f32 / (n - 1) as f32;
        let base_mb = history.get(i).copied().unwrap_or(0.0);
        let shimmer = if online {
            ((phase * 2.6 - t * 9.0).sin() * 0.45 + (phase * 1.4 + t * 5.2).cos() * 0.28)
                * (0.35 + 0.65 * t)
        } else {
            0.0
        };
        let mb = if online { (base_mb + shimmer).clamp(0.5, max_mb) } else { 1.2 };
        *pt = D2D_POINT_2F {
            x: plot_x + t * plot_w,
            y: plot_y + plot_h * (1.0 - mb / max_mb),
        };
    }

    unsafe {
        if let (Ok(fill_g), Ok(line_g)) = (factory.CreatePathGeometry(), factory.CreatePathGeometry()) {
            if let Ok(sink) = fill_g.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F { x: pts[0].x, y: plot_y + plot_h },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                for &p in &pts[..n] {
                    sink.AddLine(p);
                }
                sink.AddLine(D2D_POINT_2F { x: pts[n - 1].x, y: plot_y + plot_h });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if let Some(vg) = make_vgrad(
                        ctx,
                        plot_y,
                        plot_y + plot_h,
                        fade(secondary_col, if online { 0.34 * ga } else { 0.06 * ga }),
                        fade(secondary_col, 0.0),
                    ) {
                        ctx.FillGeometry(&fill_g, &vg, None);
                    }
                }
            }
            if let Ok(sink) = line_g.Open() {
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                for &p in &pts[1..n] {
                    sink.AddLine(p);
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    if let Some(ref br) = brush {
                        if online {
                            br.SetColor(&fade(secondary_col, 0.28 * ga));
                            ctx.DrawGeometry(&line_g, br, 4.2, None);
                        }
                        br.SetColor(&fade(secondary_col, if online { 0.96 * ga } else { 0.40 * ga }));
                        ctx.DrawGeometry(&line_g, br, 1.8, None);
                    }
                }
            }
        }
    }

    if online {
        // Traveling luminous scanner pulse with phosphorescent tail sweeping the waveform
        let scan_t = (phase * 0.34).fract();
        let scan_x = plot_x + scan_t * plot_w;
        let tail_w = plot_w * 0.24;
        let x_left = (scan_x - tail_w).max(plot_x);
        if scan_x > x_left + 1.0 {
            let tail_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: fade(gold_col, 0.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: fade(gold_col, if light { 0.18 * ga } else { 0.20 * ga }) },
            ];
            unsafe {
                if let Ok(col) = rt.CreateGradientStopCollection(&tail_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: x_left, y: plot_y },
                        endPoint: D2D_POINT_2F { x: scan_x, y: plot_y },
                    };
                    if let Ok(g_br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                        ctx.FillRectangle(
                            &RectF::new(x_left, plot_y, scan_x - x_left, plot_h).to_d2d(),
                            &g_br,
                        );
                    }
                }
                if let Some(ref br) = brush {
                    br.SetColor(&fade(gold_col, 0.55 * ga));
                    ctx.DrawLine(
                        D2D_POINT_2F { x: scan_x, y: plot_y },
                        D2D_POINT_2F { x: scan_x, y: plot_y + plot_h },
                        br,
                        1.0,
                        None,
                    );
                }
            }
        }
        let tip = pts[n - 1];
        let wave_t = (phase * 0.85).fract();
        let ring_r = (3.5 + wave_t * 11.0) * s;
        if let Some(ref br) = brush {
            unsafe {
                br.SetColor(&fade(secondary_col, (1.0 - wave_t) * 0.65 * ga));
                ctx.DrawEllipse(&D2D1_ELLIPSE { point: tip, radiusX: ring_r, radiusY: ring_r }, br, 1.2, None);
                br.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.96 * ga });
                ctx.FillEllipse(&D2D1_ELLIPSE { point: tip, radiusX: 2.8 * s, radiusY: 2.8 * s }, br);
            }
        }
    }

    draw_text(
        ctx,
        dwrite,
        fmt_xs,
        tr_lbl(en, "OS mmap 零拷贝 · 空闲 0% CPU · 点击星轨激发共振", "OS mmap zero-copy · 0% idle CPU · Click astrolabe"),
        (info_x, card.y + 170.0 * s),
        info_w,
        16.0 * s,
        fade(th.ink3, ga),
    );
}

#[inline]
fn tr_lbl<'a>(en: bool, zh: &'a str, en_s: &'a str) -> &'a str {
    if en { en_s } else { zh }
}


/// Live Daimon candidate bar preview reflecting skin, smoke opacity, layout, corner radius & motion showcase.
#[allow(clippy::too_many_arguments)]
pub fn draw_candidate_preview(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt_small: &IDWriteTextFormat,
    fmt_micro: &IDWriteTextFormat,
    pv: RectF,
    skin: UiSkin,
    opacity_pct: u8,
    radius_px: u8,
    vertical: bool,
    compact: bool,
    ga: f32,
    active_pos: f32,
    caret_phase: f32,
    star_angle: f32,
) {
    let smoke = (opacity_pct.clamp(50, 95) as f32) / 100.0;
    let rad = (radius_px.clamp(6, 20) as f32).min(16.0);
    let (bg_t, bg_b, border, _crest_mid, pill_t, pill_b, acc, pre_fg, txt_fg, idx_fg, badge_fg, badge_bg) =
        match skin {
            UiSkin::AmethystNight => (
                D2D1_COLOR_F { r: 0.10, g: 0.07, b: 0.19, a: smoke * ga },
                D2D1_COLOR_F { r: 0.04, g: 0.03, b: 0.09, a: (smoke + 0.05).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.69, g: 0.53, b: 1.00, a: 0.58 * ga },
                D2D1_COLOR_F { r: 0.80, g: 0.68, b: 1.00, a: 0.90 * ga },
                D2D1_COLOR_F { r: 0.28, g: 0.19, b: 0.48, a: 0.92 * ga },
                D2D1_COLOR_F { r: 0.14, g: 0.09, b: 0.26, a: 0.94 * ga },
                D2D1_COLOR_F { r: 0.72, g: 0.56, b: 1.00, a: 0.85 * ga },
                D2D1_COLOR_F { r: 0.96, g: 0.94, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.94, g: 0.92, b: 0.98, a: ga },
                D2D1_COLOR_F { r: 0.88, g: 0.80, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.84, g: 0.76, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.18, g: 0.11, b: 0.34, a: 0.90 * ga },
            ),
            UiSkin::IvoryGold => (
                D2D1_COLOR_F { r: 1.00, g: 0.99, b: 0.97, a: (smoke + 0.08).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.93, g: 0.90, b: 0.85, a: (smoke + 0.10).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.72, g: 0.55, b: 0.26, a: 0.58 * ga },
                D2D1_COLOR_F { r: 0.77, g: 0.20, b: 0.31, a: 0.80 * ga },
                D2D1_COLOR_F { r: 1.00, g: 1.00, b: 0.99, a: 0.98 * ga },
                D2D1_COLOR_F { r: 0.96, g: 0.92, b: 0.86, a: 0.96 * ga },
                D2D1_COLOR_F { r: 0.77, g: 0.16, b: 0.28, a: ga },
                D2D1_COLOR_F { r: 0.10, g: 0.08, b: 0.10, a: ga },
                D2D1_COLOR_F { r: 0.13, g: 0.11, b: 0.12, a: ga },
                D2D1_COLOR_F { r: 0.64, g: 0.13, b: 0.24, a: ga },
                D2D1_COLOR_F { r: 0.64, g: 0.13, b: 0.24, a: ga },
                D2D1_COLOR_F { r: 0.96, g: 0.90, b: 0.82, a: 0.96 * ga },
            ),
            UiSkin::CrimsonObsidian => (
                D2D1_COLOR_F { r: 0.075, g: 0.035, b: 0.055, a: smoke * ga },
                D2D1_COLOR_F { r: 0.020, g: 0.012, b: 0.024, a: (smoke + 0.06).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.91, g: 0.30, b: 0.38, a: 0.48 * ga },
                D2D1_COLOR_F { r: 0.92, g: 0.16, b: 0.26, a: 0.84 * ga },
                D2D1_COLOR_F { r: 0.32, g: 0.055, b: 0.11, a: 0.94 * ga },
                D2D1_COLOR_F { r: 0.13, g: 0.02, b: 0.045, a: 0.96 * ga },
                D2D1_COLOR_F { r: 0.92, g: 0.15, b: 0.24, a: ga },
                D2D1_COLOR_F { r: 0.98, g: 0.94, b: 0.95, a: ga },
                D2D1_COLOR_F { r: 0.96, g: 0.92, b: 0.93, a: ga },
                D2D1_COLOR_F { r: 1.00, g: 0.54, b: 0.60, a: ga },
                D2D1_COLOR_F { r: 1.00, g: 0.54, b: 0.60, a: ga },
                D2D1_COLOR_F { r: 0.21, g: 0.04, b: 0.08, a: 0.92 * ga },
            ),
        };

    fill_round_rect_vgrad(ctx, pv, rad, bg_t, bg_b);
    // Feathered liquid-glass top crown mist matching v2 Candidate Window & Tray
    let mist_h = (pv.h * 0.40).clamp(14.0, 28.0);
    let mist_col = if matches!(skin, UiSkin::IvoryGold) {
        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.38 * ga }
    } else {
        D2D1_COLOR_F { r: 1.0, g: 0.92, b: 0.95, a: 0.065 * ga }
    };
    fill_round_rect_vgrad(
        ctx,
        RectF::new(pv.x + 1.0, pv.y + 1.0, pv.w - 2.0, mist_h),
        (rad - 1.0).max(2.0),
        mist_col,
        D2D1_COLOR_F { a: 0.0, ..mist_col },
    );
    let Ok(br_acc) = (unsafe { ctx.CreateSolidColorBrush(&acc, None) }) else {
        return;
    };
    // Clean specular top inner rim instead of legacy star line
    let rim_pad = (rad * 0.7).clamp(6.0, 12.0);
    if pv.w > rim_pad * 2.0 + 10.0 {
        let rim_c = if matches!(skin, UiSkin::IvoryGold) {
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.80 * ga }
        } else {
            D2D1_COLOR_F { r: 1.0, g: 0.90, b: 0.94, a: 0.28 * ga }
        };
        unsafe {
            if let Ok(br_rim) = ctx.CreateSolidColorBrush(&rim_c, None) {
                ctx.DrawLine(
                    D2D_POINT_2F { x: pv.x + rim_pad, y: pv.y + 1.2 },
                    D2D_POINT_2F { x: pv.x + pv.w - rim_pad, y: pv.y + 1.2 },
                    &br_rim,
                    1.0,
                    None,
                );
            }
        }
    }
    stroke_round_rect(ctx, pv, rad, border, 1.0);

    let measure_w = |fmt: &IDWriteTextFormat, txt: &str| -> f32 {
        let wide: Vec<u16> = HSTRING::from(txt).as_wide().to_vec();
        unsafe {
            dwrite
                .CreateTextLayout(&wide, fmt, 256.0, 48.0)
                .ok()
                .and_then(|l| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m).ok()?;
                    Some(m.widthIncludingTrailingWhitespace)
                })
                .unwrap_or(txt.chars().count() as f32 * 9.0)
        }
    };

    let py = pv.y + if compact { 6.0 } else { 8.0 };
    let pre_txt = "ni'hao";
    let pre_fmt = if compact { fmt_micro } else { fmt_small };
    draw_text(
        ctx,
        dwrite,
        pre_fmt,
        pre_txt,
        (pv.x + 10.0, py),
        pv.w - 46.0,
        18.0,
        pre_fg,
    );
    let pre_w = measure_w(pre_fmt, pre_txt);
    let cx = pv.x + 10.0 + pre_w + 3.0;
    let caret_alpha = if caret_phase == 0.0 {
        1.0
    } else {
        0.38 + 0.62 * (0.5 + 0.5 * caret_phase.sin())
    };
    fill_round_rect(ctx, RectF::new(cx, py + 1.5, 1.8, 12.0), 0.9, fade(acc, caret_alpha));

    let br_rect = RectF::new(pv.x + pv.w - 28.0, py, 19.0, 14.0);
    fill_round_rect(ctx, br_rect, 4.0, badge_bg);
    draw_text_centered(ctx, dwrite, fmt_micro, "中", br_rect, badge_fg);

    let div_y = pv.y + if compact { 24.0 } else { 28.0 };
    emblem::draw_star_divider(factory, ctx, pv.x + 9.0, pv.x + pv.w - 9.0, div_y, 1.8, border, &br_acc);

    if vertical {
        let rows = [
            ("1. 你好", false),
            ("2. 拟好", false),
            ("3. 你好吗", true),
        ];
        let ap = active_pos.clamp(0.0, 2.0);
        let pill_r = RectF::new(pv.x + 8.0, div_y + 6.0 + ap * 24.0, pv.w - 16.0, 21.0);
        fill_round_rect_vgrad(ctx, pill_r, 5.0, pill_t, pill_b);
        stroke_round_rect(ctx, pill_r, 5.0, acc, 0.85);
        fill_round_rect(ctx, RectF::new(pill_r.x + 1.5, pill_r.y + 3.5, 2.0, pill_r.h - 7.0), 1.0, acc);
        let sel_nearest = ap.round() as usize;
        for (i, (label, is_star)) in rows.iter().enumerate() {
            let ry = div_y + 6.0 + i as f32 * 24.0;
            let row_r = RectF::new(pv.x + 8.0, ry, pv.w - 16.0, 21.0);
            draw_text(
                ctx,
                dwrite,
                fmt_micro,
                label,
                (row_r.x + 8.0, row_r.y + 3.0),
                row_r.w - 28.0,
                16.0,
                if i == sel_nearest { idx_fg } else { txt_fg },
            );
            if *is_star {
                let pulse = 0.82 + 0.18 * (star_angle * 2.0).sin();
                let (so, co) = star_angle.sin_cos();
                fill_sparkle_star4(
                    factory,
                    ctx,
                    row_r.x + row_r.w - 12.0,
                    row_r.y + row_r.h * 0.5,
                    4.6 * pulse,
                    1.5 * pulse,
                    badge_fg,
                );
                fill_sparkle_star4(
                    factory,
                    ctx,
                    row_r.x + row_r.w - 12.0 + co * 5.8,
                    row_r.y + row_r.h * 0.5 + so * 4.4,
                    2.1,
                    0.7,
                    badge_fg,
                );
            }
        }
    } else {
        let c_fmt = if compact { fmt_micro } else { fmt_small };
        let c1 = if compact { "1.你好" } else { "1. 你好" };
        let c2 = if compact { "2.拟好" } else { "2. 拟好" };
        let c3 = if compact { "3.你好吗" } else { "3. 你好吗" };
        let c4 = "4. 尼好";
        let pill_h = if compact { 20.0 } else { 24.0 };
        let py_pill = div_y + if compact { 7.0 } else { 9.0 };
        let ty = py_pill + if compact { 3.0 } else { 4.0 };
        let gap_c = if compact { 6.0 } else { 11.0 };
        let pad_x = if compact { 6.0 } else { 9.0 };
        let right_lim = pv.x + pv.w - 10.0;

        let labels = [c1, c2, c3, c4];
        let mut slots: [(f32, f32, bool); 4] = [(0.0, 0.0, false); 4];
        let mut cx_cur = pv.x + 8.0;
        let mut visible_count = 0usize;
        for (i, lbl) in labels.iter().enumerate() {
            if compact && i == 3 {
                break;
            }
            let tw = measure_w(c_fmt, lbl);
            let extra_star = if i == 2 { if compact { 12.0 } else { 18.0 } } else { 0.0 };
            let sw = tw + pad_x * 2.0 + extra_star;
            if i > 0 && cx_cur + tw + extra_star > right_lim {
                break;
            }
            slots[i] = (cx_cur, sw, true);
            cx_cur += sw + gap_c - (if i == 0 { 0.0 } else { 2.0 });
            visible_count = i + 1;
        }

        // Smoothly interpolate active liquid-glass pill across visible candidate slots
        if visible_count > 0 {
            let ap = active_pos.clamp(0.0, (visible_count - 1) as f32);
            let idx0 = ap.floor() as usize;
            let idx1 = (idx0 + 1).min(visible_count - 1);
            let frac = ap - idx0 as f32;
            let mx = slots[idx0].0 + (slots[idx1].0 - slots[idx0].0) * frac;
            let mw = slots[idx0].1 + (slots[idx1].1 - slots[idx0].1) * frac;
            let mp = RectF::new(mx, py_pill, mw, pill_h);
            fill_round_rect_vgrad(ctx, mp, 6.0, pill_t, pill_b);
            stroke_round_rect(ctx, mp, 6.0, acc, 0.85);
            fill_round_rect(ctx, RectF::new(mp.x + 1.5, mp.y + 4.0, 2.0, mp.h - 8.0), 1.0, acc);

            let sel_nearest = ap.round() as usize;
            for (i, lbl) in labels.iter().enumerate().take(visible_count) {
                let (sx0, sw, vis) = slots[i];
                if !vis {
                    continue;
                }
                let col = if i == sel_nearest {
                    idx_fg
                } else if i == 2 {
                    badge_fg
                } else {
                    txt_fg
                };
                if i == 2 {
                    let tw = measure_w(c_fmt, lbl);
                    draw_text(ctx, dwrite, c_fmt, lbl, (sx0 + pad_x, ty), (sw - pad_x).max(16.0), 16.0, col);
                    let pulse = 0.84 + 0.16 * (star_angle * 2.0).sin();
                    let (so, co) = star_angle.sin_cos();
                    let stx = (sx0 + pad_x + tw + if compact { 5.0 } else { 7.0 }).min(right_lim - 6.0);
                    let sty = ty + if compact { 7.0 } else { 8.0 };
                    fill_sparkle_star4(factory, ctx, stx, sty, (if compact { 3.6 } else { 4.6 }) * pulse, (if compact { 1.2 } else { 1.5 }) * pulse, badge_fg);
                    fill_sparkle_star4(factory, ctx, stx + co * 4.8, sty + so * 4.0, if compact { 1.7 } else { 2.1 }, 0.65, badge_fg);
                } else {
                    draw_text_centered(ctx, dwrite, c_fmt, lbl, RectF::new(sx0, py_pill, sw, pill_h), col);
                }
            }
        }
    }
}

/// Pure Direct2D text input field with password masking and automatic zeroization on clear/drop.
pub struct D2dField {
    pub value: String,
    pub placeholder: &'static str,
    pub password: bool,
    pub caret: usize,
    pub select_all: bool,
}

impl Drop for D2dField {
    fn drop(&mut self) {
        if self.password && !self.value.is_empty() {
            zeroize_string(&mut self.value);
        }
    }
}

impl D2dField {
    pub fn new(value: String, placeholder: &'static str, password: bool) -> Self {
        let caret = value.chars().count();
        Self {
            value,
            placeholder,
            password,
            caret,
            select_all: false,
        }
    }

    pub fn set_text(&mut self, text: &str) {
        if self.password && !self.value.is_empty() {
            zeroize_string(&mut self.value);
        }
        self.value = text.to_owned();
        self.caret = self.value.chars().count();
        self.select_all = false;
    }

    pub fn display_text(&self) -> String {
        if self.password {
            "•".repeat(self.value.chars().count())
        } else {
            self.value.clone()
        }
    }

    fn byte_idx(&self, char_pos: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_pos)
            .map(|(i, _)| i)
            .unwrap_or(self.value.len())
    }

    pub fn insert_str(&mut self, s: &str) {
        if self.select_all {
            if self.password {
                zeroize_string(&mut self.value);
            } else {
                self.value.clear();
            }
            self.caret = 0;
            self.select_all = false;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        let bi = self.byte_idx(self.caret);
        self.value.insert_str(bi, &clean);
        self.caret += clean.chars().count();
    }

    pub fn backspace(&mut self) {
        if self.select_all {
            zeroize_string(&mut self.value);
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret > 0 {
            let end = self.byte_idx(self.caret);
            let start = self.byte_idx(self.caret - 1);
            self.value.replace_range(start..end, "");
            self.caret -= 1;
        }
    }

    pub fn delete_fwd(&mut self) {
        if self.select_all {
            zeroize_string(&mut self.value);
            self.caret = 0;
            self.select_all = false;
            return;
        }
        let len = self.value.chars().count();
        if self.caret < len {
            let start = self.byte_idx(self.caret);
            let end = self.byte_idx(self.caret + 1);
            self.value.replace_range(start..end, "");
        }
    }
}
