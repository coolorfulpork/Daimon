// SPDX-License-Identifier: Apache-2.0
//! Hand-crafted glass controls and Daimon signature visualizations on Direct2D 1.1:
//! spring switches, glowing sliders with bouncing value pills, keycaps, ripples,
//! top inner specular highlight arcs, crimson glass memory vial, live candidate
//! preview, and zeroized pure-D2D text inputs.

use crate::emblem;
use crate::panel_math::{approach, saturate, RectF};
use crate::panel_theme::{fade, lerp_color, with_alpha, PanelTheme, UiSkin};
use crate::settings_store::zeroize_string;
use std::f32::consts::PI;
use std::mem::ManuallyDrop;
use windows::core::{Interface, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1LinearGradientBrush,
    ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_SMALL, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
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
    let r = t01 * base * 1.7 * 0.5;
    if r <= 0.0 {
        return;
    }
    let a = (1.0 - t01) * 0.9;
    soft_blob(ctx, center, r, fade(th.ripple, a), 10);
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

    let knob_h = r.h - 6.0 * s;
    let knob_w = knob_h + 2.0 * s * press;
    let margin = 3.0 * s;
    let travel = r.w - margin * 2.0 - knob_h;
    let kx = r.x + margin + travel * *anim;
    let ky = r.y + (r.h - knob_h) * 0.5;
    let krect = RectF::new(kx, ky, knob_w, knob_h);

    soft_blob(
        ctx,
        (kx + knob_w * 0.5, ky + knob_h * 0.5 + 2.0 * s),
        knob_h * 0.78,
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.48 * ga },
        8,
    );
    let knob_col = fade(lerp_color(th.knob, th.knob_on, t), ga);
    fill_round_rect(ctx, krect, knob_h * 0.5, knob_col);
}

/// Model thinking-effort style slider: thick recessed crystal channel, 5
/// illuminated milestone nodes (free continuous dragging — never snapped to
/// milestones), luminous gradient fill, multi-ring crystal thumb, and bouncing
/// monospace value pill.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_slider(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    mono_fmt: &IDWriteTextFormat,
    r: RectF,
    s: f32,
    th: &PanelTheme,
    vmin: f32,
    vmax: f32,
    value: f32,
    label: &str,
    pop: f32,
    hovered: bool,
    active: bool,
    ga: f32,
) {
    let pop_scale = if pop > 0.0 {
        let q = 1.0 - pop;
        1.0 + 0.12 * (q * PI).sin()
    } else {
        1.0
    };
    let range = (vmax - vmin).max(1e-5);
    let p = saturate((value - vmin) / range);

    let pill_w = 68.0 * s;
    let gap = 14.0 * s;
    let x0 = r.x;
    let x1 = (r.x + r.w - pill_w - gap).max(x0 + 48.0 * s);
    let track_w = x1 - x0;
    let cy = r.y + r.h * 0.5;

    // 1. Thick recessed sculpted crystal track
    let track_h = 8.0 * s;
    let track = RectF::new(x0, cy - track_h * 0.5, track_w, track_h);
    fill_round_rect(ctx, track, track_h * 0.5, fade(th.track, ga * 0.95));
    stroke_round_rect(
        ctx,
        track,
        track_h * 0.5,
        fade(th.hair, ga * 1.4),
        1.0,
    );

    // 2. Luminous horizontal gradient energy fill
    let fill_x = x0 + track_w * p;
    if fill_x > x0 + 2.0 {
        let fw = (fill_x - x0).max(track_h);
        let fill_r = RectF::new(x0, track.y, fw.min(track_w), track_h);
        soft_blob(
            ctx,
            (fill_r.x + fill_r.w * 0.5, cy),
            (fill_r.w * 0.55).max(10.0 * s),
            fade(th.accent, (if active { 0.24 } else { 0.13 }) * ga),
            6,
        );
        let rt: &ID2D1RenderTarget = ctx;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: fade(th.accent_b, ga) },
            D2D1_GRADIENT_STOP { position: 0.72, color: fade(th.accent_a, ga) },
            D2D1_GRADIENT_STOP { position: 1.0, color: fade(th.accent_ink, 0.92 * ga) },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: fill_r.x, y: cy },
                    endPoint: D2D_POINT_2F { x: fill_r.x + fill_r.w, y: cy },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillRoundedRectangle(&fill_r.rounded(track_h * 0.5), &br);
                }
            }
        }
    }

    // 3. Five illuminated effort milestone nodes (visual landmarks only; continuous stop!)
    let node_pad = 4.0 * s;
    let span = (track_w - node_pad * 2.0).max(8.0);
    for i in 0..5 {
        let frac = i as f32 * 0.25;
        let nx = x0 + node_pad + span * frac;
        let lit = nx <= fill_x + 1.0;
        let nr = if lit { 2.2 * s } else { 1.8 * s };
        let nc = if lit {
            D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.98, a: 0.88 * ga }
        } else {
            fade(th.ink3, 0.45 * ga)
        };
        unsafe {
            if let Ok(br) = ctx.CreateSolidColorBrush(&nc, None) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: nx, y: cy },
                        radiusX: nr,
                        radiusY: nr,
                    },
                    &br,
                );
            }
        }
    }

    // 4. Sculpted multi-ring crystal thumb
    let thumb_r = 7.5 * s * if active { 1.15 } else if hovered { 1.06 } else { 1.0 };
    let halo_r = thumb_r + if active { 6.5 } else if hovered { 5.2 } else { 3.8 } * s;
    soft_blob(
        ctx,
        (fill_x, cy),
        halo_r,
        fade(th.accent, (if active { 0.40 } else if hovered { 0.28 } else { 0.18 }) * ga),
        8,
    );
    soft_blob(
        ctx,
        (fill_x, cy + 2.0 * s),
        thumb_r * 1.35,
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.42 * ga },
        6,
    );
    unsafe {
        if let Ok(br_ring) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.96 * ga }, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: thumb_r,
                    radiusY: thumb_r,
                },
                &br_ring,
            );
        }
        if let Ok(br_edge) = ctx.CreateSolidColorBrush(&fade(th.accent_rim, ga), None) {
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: thumb_r,
                    radiusY: thumb_r,
                },
                &br_edge,
                1.2,
                None,
            );
        }
        if let Ok(br_core) = ctx.CreateSolidColorBrush(&fade(th.accent, ga), None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: thumb_r * 0.42,
                    radiusY: thumb_r * 0.42,
                },
                &br_core,
            );
        }
        if let Ok(br_spec) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.95 * ga }, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x - thumb_r * 0.28, y: cy - thumb_r * 0.28 },
                    radiusX: thumb_r * 0.20,
                    radiusY: thumb_r * 0.20,
                },
                &br_spec,
            );
        }
    }

    // 5. Bouncing crystal value pill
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
    let bg = if selected {
        fade(th.accent_soft, ga)
    } else if hovered {
        fade(th.rail_hover, ga)
    } else {
        fade(th.chip_bg, ga)
    };
    let border = if selected {
        fade(th.accent_rim, ga)
    } else {
        fade(th.hair, ga)
    };
    let fg = if selected {
        fade(th.gold, ga)
    } else {
        fade(th.ink2, ga)
    };
    fill_round_rect(ctx, r, rad, bg);
    stroke_round_rect(ctx, r, rad, border, if selected { 1.15 } else { 1.0 });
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
    let rad = r.h * 0.5;
    if primary {
        let top = if hovered {
            lerp_color(th.btn_top, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, 0.16)
        } else {
            th.btn_top
        };
        let bot = if hovered {
            lerp_color(th.btn_bot, th.btn_top, 0.18)
        } else {
            th.btn_bot
        };
        fill_round_rect_vgrad(ctx, r, rad, fade(top, ga), fade(bot, ga));
        stroke_round_rect(ctx, r, rad, fade(th.glass_line, ga * 0.85), if hovered { 1.1 } else { 0.85 });
        top_inner_highlight(
            factory,
            ctx,
            r,
            rad,
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.45 * ga },
        );
        draw_text_centered(ctx, dwrite, fmt, label, r, fade(th.btn_text, ga));
    } else {
        let top = if hovered { th.accent_soft } else { th.card_top };
        let bot = if hovered { th.card_top } else { th.card_bot };
        fill_round_rect_vgrad(ctx, r, rad, fade(top, ga), fade(bot, ga));
        stroke_round_rect(
            ctx,
            r,
            rad,
            fade(if hovered { th.accent_rim } else { th.glass_line }, ga),
            1.0,
        );
        top_inner_highlight(factory, ctx, r, rad, fade(th.glass_line, 0.45 * ga));
        draw_text_centered(ctx, dwrite, fmt, label, r, fade(th.ink, ga));
    }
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

/// Crisp dual-bevel crystal-cut border with cursor-reactive specular rim glint.
#[allow(clippy::too_many_arguments)]
pub fn draw_crystal_border(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    th: &PanelTheme,
    refract: bool,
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
    // Cursor-tracking specular / prismatic rim glint
    if refract && r.w > 24.0 && r.h > 24.0 {
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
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
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.92, g: 0.97, b: 1.0, a: 0.55 * prox * ga } },
                D2D1_GRADIENT_STOP { position: 0.45, color: fade(th.accent_rim, 0.36 * prox * ga) },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
            ];
            let _ = (cx, cy, factory);
            unsafe {
                if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: rad_c,
                        gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        radiusX: span,
                        radiusY: span,
                    };
                    if let Ok(br) = ctx.CreateRadialGradientBrush(&props, None, &col) {
                        ctx.DrawRoundedRectangle(&r.rounded(radius), &br, 1.45, None);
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

/// 3D faceted crystal glass jar with dark obsidian diamond-cut stopper, narrow
/// neck, crystal-clear volumetric ruby liquid, internal geometric facets, and
/// prismatic rainbow dispersion edge glints.
#[allow(clippy::too_many_arguments)]
pub fn draw_crimson_glass_vial(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    r: RectF,
    fill_ratio: f32,
    phase: f32,
    online: bool,
    th: &PanelTheme,
    ga: f32,
) {
    let rt: &ID2D1RenderTarget = ctx;
    let pt = |nx: f32, ny: f32| D2D_POINT_2F {
        x: r.x + r.w * nx,
        y: r.y + r.h * ny,
    };
    let fill_poly = |pts: &[D2D_POINT_2F], col: D2D1_COLOR_F| unsafe {
        if pts.len() < 3 || col.a <= 0.002 {
            return;
        }
        if let (Ok(geom), Ok(br)) = (factory.CreatePathGeometry(), ctx.CreateSolidColorBrush(&col, None)) {
            if let Ok(sink) = geom.Open() {
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                ctx.FillGeometry(&geom, &br, None);
            }
        }
    };
    let draw_line_c = |a: D2D_POINT_2F, b: D2D_POINT_2F, col: D2D1_COLOR_F, w: f32| unsafe {
        if let Ok(br) = ctx.CreateSolidColorBrush(&col, None) {
            ctx.DrawLine(a, b, &br, w, None);
        }
    };
    let draw_prism_line = |a: D2D_POINT_2F, b: D2D_POINT_2F, w: f32, alpha: f32| unsafe {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.65, g: 0.94, b: 1.00, a: 0.85 * alpha } },
            D2D1_GRADIENT_STOP { position: 0.35, color: D2D1_COLOR_F { r: 1.00, g: 1.00, b: 1.00, a: 0.95 * alpha } },
            D2D1_GRADIENT_STOP { position: 0.68, color: D2D1_COLOR_F { r: 1.00, g: 0.84, b: 0.56, a: 0.85 * alpha } },
            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.96, g: 0.58, b: 0.98, a: 0.80 * alpha } },
        ];
        if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b };
            if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                ctx.DrawLine(a, b, &br, w, None);
            }
        }
    };

    // Wide, squat luxury crystal decanter proportions (matching reference)
    let body_outer = [
        pt(0.415, 0.242),
        pt(0.585, 0.242),
        pt(0.592, 0.322),
        pt(0.760, 0.378),
        pt(0.872, 0.460),
        pt(0.896, 0.695),
        pt(0.838, 0.840),
        pt(0.675, 0.955),
        pt(0.325, 0.955),
        pt(0.162, 0.840),
        pt(0.104, 0.695),
        pt(0.128, 0.460),
        pt(0.240, 0.378),
        pt(0.408, 0.322),
    ];
    let body_inner = [
        pt(0.155, 0.478),
        pt(0.265, 0.402),
        pt(0.422, 0.352),
        pt(0.578, 0.352),
        pt(0.735, 0.402),
        pt(0.845, 0.478),
        pt(0.862, 0.688),
        pt(0.808, 0.818),
        pt(0.658, 0.916),
        pt(0.342, 0.916),
        pt(0.192, 0.818),
        pt(0.138, 0.688),
    ];

    unsafe {
        // 1. Soft crimson ambient floor aura beneath decanter
        let aura_c = pt(0.50, 0.72);
        let aura_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.14,
                    b: 0.28,
                    a: if online { 0.42 * ga } else { 0.10 * ga },
                },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            },
        ];
        if let Some(a) = emblem::make_radial_aura(rt, aura_c, r.w * 0.56, &aura_stops) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: aura_c,
                    radiusX: r.w * 0.54,
                    radiusY: r.h * 0.34,
                },
                &a,
            );
        }

        // 2. Translucent crystal body back tint + thick glass side strips
        fill_poly(&body_outer, D2D1_COLOR_F { r: 0.80, g: 0.88, b: 0.96, a: (if th.night { 0.08 } else { 0.22 }) * ga });
        fill_poly(&[pt(0.128, 0.460), pt(0.155, 0.478), pt(0.138, 0.688), pt(0.104, 0.695)], D2D1_COLOR_F { r: 0.95, g: 0.98, b: 1.0, a: 0.26 * ga });
        fill_poly(&[pt(0.872, 0.460), pt(0.845, 0.478), pt(0.862, 0.688), pt(0.896, 0.695)], D2D1_COLOR_F { r: 0.85, g: 0.92, b: 1.0, a: 0.18 * ga });
        // Thick clear refractive crystal base slab
        fill_poly(&[pt(0.162, 0.840), pt(0.342, 0.916), pt(0.658, 0.916), pt(0.838, 0.840), pt(0.675, 0.955), pt(0.325, 0.955)], D2D1_COLOR_F { r: 0.88, g: 0.92, b: 0.98, a: 0.28 * ga });

        // Subtle back-wall crystal facets (behind liquid)
        let back_col = D2D1_COLOR_F { r: 0.90, g: 0.95, b: 1.0, a: 0.15 * ga };
        draw_line_c(pt(0.240, 0.378), pt(0.500, 0.505), back_col, 0.75);
        draw_line_c(pt(0.760, 0.378), pt(0.500, 0.505), back_col, 0.75);
        draw_line_c(pt(0.500, 0.340), pt(0.500, 0.915), back_col, 0.7);
        draw_line_c(pt(0.325, 0.955), pt(0.500, 0.810), back_col, 0.75);
        draw_line_c(pt(0.675, 0.955), pt(0.500, 0.810), back_col, 0.75);

        // 3. Clipped jewel-clear volumetric ruby liquid inside faceted cavity
        let inner_geom = factory.CreatePathGeometry().ok().and_then(|g| {
            let sink = g.Open().ok()?;
            sink.BeginFigure(body_inner[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&body_inner[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            Some(g)
        });
        if let (Some(clip_g), Ok(layer)) = (inner_geom, ctx.CreateLayer(None)) {
            let mut lp = D2D1_LAYER_PARAMETERS {
                contentBounds: r.to_d2d(),
                geometricMask: ManuallyDrop::new(clip_g.cast::<ID2D1Geometry>().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);

            let clamped = if online { fill_ratio.clamp(0.18, 0.92) } else { 0.12 };
            let liq_top_y = r.y + r.h * (0.90 - clamped * 0.44);
            let slosh = if online { (phase * 1.8).sin() * 1.6 } else { 0.0 };
            let liq_rect = D2D_RECT_F {
                left: r.x + r.w * 0.11,
                top: liq_top_y + slosh,
                right: r.x + r.w * 0.89,
                bottom: r.y + r.h * 0.94,
            };
            if let Some(lg) = make_vgrad(
                ctx,
                liq_rect.top,
                liq_rect.bottom,
                D2D1_COLOR_F { r: 0.92, g: 0.14, b: 0.22, a: 0.82 * ga },
                D2D1_COLOR_F { r: 0.36, g: 0.03, b: 0.08, a: 0.96 * ga },
            ) {
                ctx.FillRectangle(&liq_rect, &lg);
            }

            // Deep wine edges + glowing ruby caustics core
            let core_c = D2D_POINT_2F {
                x: r.x + r.w * 0.50,
                y: (liq_rect.top + liq_rect.bottom) * 0.52,
            };
            let core_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.00, g: 0.30, b: 0.36, a: 0.68 * ga } },
                D2D1_GRADIENT_STOP { position: 0.60, color: D2D1_COLOR_F { r: 0.76, g: 0.07, b: 0.14, a: 0.26 * ga } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.24, g: 0.01, b: 0.04, a: 0.0 } },
            ];
            if let Some(cg) = emblem::make_radial_aura(rt, core_c, r.w * 0.36, &core_stops) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: core_c,
                        radiusX: r.w * 0.36,
                        radiusY: (liq_rect.bottom - liq_rect.top).max(12.0) * 0.56,
                    },
                    &cg,
                );
            }

            // Internal faceted ruby light/shadow planes
            fill_poly(&[pt(0.50, 0.52), pt(0.24, 0.69), pt(0.46, 0.90)], D2D1_COLOR_F { r: 1.0, g: 0.38, b: 0.44, a: 0.16 * ga });
            fill_poly(&[pt(0.50, 0.52), pt(0.76, 0.69), pt(0.54, 0.90)], D2D1_COLOR_F { r: 0.16, g: 0.01, b: 0.03, a: 0.22 * ga });
            fill_poly(&[pt(0.14, 0.69), pt(0.32, 0.91), pt(0.20, 0.82)], D2D1_COLOR_F { r: 1.0, g: 0.25, b: 0.30, a: 0.24 * ga });

            // 3D perspective meniscus ellipse + bright glossy liquid rim
            let men_c = D2D_POINT_2F { x: r.x + r.w * 0.50, y: liq_top_y + slosh };
            let men_e = D2D1_ELLIPSE {
                point: men_c,
                radiusX: r.w * 0.36,
                radiusY: r.h * 0.044,
            };
            if let Ok(mb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.00, g: 0.30, b: 0.36, a: 0.88 * ga }, None) {
                ctx.FillEllipse(&men_e, &mb);
            }
            if let Ok(mr) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.00, g: 0.80, b: 0.84, a: 0.94 * ga }, None) {
                ctx.DrawEllipse(&men_e, &mr, 1.15, None);
            }

            // Rising translucent micro-bubbles when online
            if online {
                if let Ok(bb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 0.90, b: 0.94, a: 0.64 * ga }, None) {
                    let span = (liq_rect.bottom - liq_rect.top - 10.0).max(8.0);
                    for i in 0..5 {
                        let fi = i as f32;
                        let prog = ((phase * (0.24 + fi * 0.05) + fi * 0.19) % 1.0).clamp(0.0, 1.0);
                        let bx = r.x + r.w * (0.28 + fi * 0.11) + (phase * 1.5 + fi).sin() * 2.0;
                        let by = liq_rect.bottom - 6.0 - prog * span;
                        let br_r = 1.0 + (i % 3) as f32 * 0.5;
                        ctx.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx, y: by }, radiusX: br_r, radiusY: br_r }, &bb);
                    }
                }
            }

            ctx.PopLayer();
            ManuallyDrop::drop(&mut lp.geometricMask);
            ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        // Reflected ruby glint inside thick refractive base slab
        fill_poly(&[pt(0.35, 0.916), pt(0.50, 0.948), pt(0.65, 0.916)], D2D1_COLOR_F { r: 0.94, g: 0.18, b: 0.28, a: if online { 0.42 * ga } else { 0.12 * ga } });

        // 4. Front-wall cut-crystal triangular facet planes
        fill_poly(&[pt(0.240, 0.378), pt(0.408, 0.322), pt(0.500, 0.455), pt(0.265, 0.535)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.145 * ga });
        fill_poly(&[pt(0.760, 0.378), pt(0.592, 0.322), pt(0.500, 0.455), pt(0.735, 0.535)], D2D1_COLOR_F { r: 0.86, g: 0.92, b: 1.0, a: 0.075 * ga });
        fill_poly(&[pt(0.128, 0.460), pt(0.240, 0.378), pt(0.265, 0.535)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.18 * ga });
        fill_poly(&[pt(0.265, 0.535), pt(0.500, 0.455), pt(0.735, 0.535), pt(0.500, 0.695)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.055 * ga });
        fill_poly(&[pt(0.104, 0.695), pt(0.265, 0.535), pt(0.500, 0.695), pt(0.162, 0.840)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.045 * ga });
        fill_poly(&[pt(0.325, 0.955), pt(0.500, 0.885), pt(0.675, 0.955)], D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: 0.22 * ga });

        // 5. Front diamond/triangle crystal lattice ridges
        let edge_col = D2D1_COLOR_F { r: 0.92, g: 0.96, b: 1.0, a: (if th.night { 0.58 } else { 0.72 }) * ga };
        let soft_edge = D2D1_COLOR_F { r: 0.88, g: 0.94, b: 1.0, a: (if th.night { 0.36 } else { 0.52 }) * ga };
        let lattice: &[(f32, f32, f32, f32)] = &[
            (0.408, 0.322, 0.500, 0.455), (0.592, 0.322, 0.500, 0.455),
            (0.240, 0.378, 0.500, 0.455), (0.760, 0.378, 0.500, 0.455),
            (0.240, 0.378, 0.265, 0.535), (0.760, 0.378, 0.735, 0.535),
            (0.128, 0.460, 0.265, 0.535), (0.872, 0.460, 0.735, 0.535),
            (0.500, 0.455, 0.265, 0.535), (0.500, 0.455, 0.735, 0.535),
            (0.265, 0.535, 0.735, 0.535),
            (0.104, 0.695, 0.265, 0.535), (0.896, 0.695, 0.735, 0.535),
            (0.265, 0.535, 0.500, 0.695), (0.735, 0.535, 0.500, 0.695),
            (0.104, 0.695, 0.500, 0.695), (0.896, 0.695, 0.500, 0.695),
            (0.162, 0.840, 0.500, 0.695), (0.838, 0.840, 0.500, 0.695),
            (0.325, 0.955, 0.500, 0.695), (0.675, 0.955, 0.500, 0.695),
            (0.162, 0.840, 0.265, 0.535), (0.838, 0.840, 0.735, 0.535),
            (0.325, 0.955, 0.500, 0.885), (0.675, 0.955, 0.500, 0.885),
            (0.162, 0.840, 0.500, 0.885), (0.838, 0.840, 0.500, 0.885),
            (0.415, 0.282, 0.585, 0.282), (0.408, 0.322, 0.592, 0.322),
        ];
        for &(x0, y0, x1, y1) in lattice {
            draw_line_c(pt(x0, y0), pt(x1, y1), soft_edge, 0.85);
        }

        // Prismatic rainbow dispersion glints on 5 key cut-crystal ridges
        draw_prism_line(pt(0.265, 0.535), pt(0.500, 0.455), 1.45, ga);
        draw_prism_line(pt(0.128, 0.460), pt(0.265, 0.535), 1.35, ga * 0.92);
        draw_prism_line(pt(0.735, 0.535), pt(0.872, 0.460), 1.30, ga * 0.88);
        draw_prism_line(pt(0.500, 0.695), pt(0.735, 0.535), 1.25, ga * 0.80);
        draw_prism_line(pt(0.500, 0.885), pt(0.838, 0.840), 1.20, ga * 0.78);

        // Crisp outer crystal silhouette stroke
        for w in body_outer.windows(2) {
            draw_line_c(w[0], w[1], edge_col, 1.35);
        }
        draw_line_c(body_outer[body_outer.len() - 1], body_outer[0], edge_col, 1.35);

        // 6. Slender flared crystal neck collar lip
        fill_poly(&[pt(0.375, 0.214), pt(0.625, 0.214), pt(0.602, 0.246), pt(0.398, 0.246)], D2D1_COLOR_F { r: 0.42, g: 0.48, b: 0.56, a: 0.90 * ga });
        draw_line_c(pt(0.375, 0.214), pt(0.625, 0.214), D2D1_COLOR_F { r: 0.94, g: 0.97, b: 1.0, a: 0.88 * ga }, 1.15);
        draw_line_c(pt(0.398, 0.246), pt(0.602, 0.246), D2D1_COLOR_F { r: 0.16, g: 0.18, b: 0.24, a: 0.92 * ga }, 1.0);

        // 7. Glossy black-obsidian diamond-cut faceted crystal stopper
        let stop_outline = [
            pt(0.375, 0.042), pt(0.625, 0.042), pt(0.715, 0.112),
            pt(0.618, 0.194), pt(0.382, 0.194), pt(0.285, 0.112),
        ];
        fill_poly(&stop_outline, D2D1_COLOR_F { r: 0.10, g: 0.12, b: 0.16, a: 0.98 * ga });
        fill_poly(&[pt(0.375, 0.042), pt(0.500, 0.042), pt(0.435, 0.112), pt(0.285, 0.112)], D2D1_COLOR_F { r: 0.58, g: 0.64, b: 0.74, a: 0.72 * ga });
        fill_poly(&[pt(0.500, 0.042), pt(0.625, 0.042), pt(0.565, 0.112), pt(0.435, 0.112)], D2D1_COLOR_F { r: 0.34, g: 0.39, b: 0.48, a: 0.76 * ga });
        fill_poly(&[pt(0.625, 0.042), pt(0.715, 0.112), pt(0.565, 0.112)], D2D1_COLOR_F { r: 0.16, g: 0.19, b: 0.26, a: 0.84 * ga });
        fill_poly(&[pt(0.285, 0.112), pt(0.435, 0.112), pt(0.382, 0.194)], D2D1_COLOR_F { r: 0.22, g: 0.26, b: 0.34, a: 0.86 * ga });
        fill_poly(&[pt(0.435, 0.112), pt(0.565, 0.112), pt(0.500, 0.194)], D2D1_COLOR_F { r: 0.06, g: 0.08, b: 0.12, a: 0.92 * ga });
        fill_poly(&[pt(0.565, 0.112), pt(0.715, 0.112), pt(0.618, 0.194)], D2D1_COLOR_F { r: 0.26, g: 0.30, b: 0.40, a: 0.80 * ga });
        let stop_hi = D2D1_COLOR_F { r: 0.82, g: 0.88, b: 0.96, a: 0.68 * ga };
        for w in stop_outline.windows(2) {
            draw_line_c(w[0], w[1], stop_hi, 1.0);
        }
        draw_line_c(stop_outline[stop_outline.len() - 1], stop_outline[0], stop_hi, 1.0);
        draw_line_c(pt(0.285, 0.112), pt(0.715, 0.112), D2D1_COLOR_F { r: 0.92, g: 0.96, b: 1.0, a: 0.48 * ga }, 0.8);
        draw_line_c(pt(0.375, 0.042), pt(0.435, 0.112), stop_hi, 0.7);
        draw_line_c(pt(0.625, 0.042), pt(0.565, 0.112), stop_hi, 0.7);
        draw_line_c(pt(0.435, 0.112), pt(0.500, 0.194), stop_hi, 0.7);
        draw_line_c(pt(0.565, 0.112), pt(0.500, 0.194), stop_hi, 0.7);

        // 8. Clean 35 MB gold reference tick neatly beside the wide crystal body
        let mark_y = r.y + r.h * (0.90 - (35.0 / 50.0) * 0.44);
        if let Ok(br_mark) = ctx.CreateSolidColorBrush(&fade(th.gold, ga * 0.90), None) {
            ctx.DrawLine(
                D2D_POINT_2F { x: r.x + r.w * 0.895, y: mark_y },
                D2D_POINT_2F { x: r.x + r.w * 0.995, y: mark_y },
                &br_mark,
                1.3,
                None,
            );
        }
    }
}

/// Live Daimon candidate bar preview reflecting skin, smoke opacity, layout & corner radius.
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
) {
    let smoke = (opacity_pct.clamp(50, 95) as f32) / 100.0;
    let rad = (radius_px.clamp(6, 20) as f32).min(16.0);
    let (bg_t, bg_b, border, crest_mid, pill_t, pill_b, acc, pre_fg, txt_fg, idx_fg, badge_fg, badge_bg) =
        match skin {
            UiSkin::AmethystNight => (
                D2D1_COLOR_F { r: 0.10, g: 0.07, b: 0.19, a: smoke * ga },
                D2D1_COLOR_F { r: 0.04, g: 0.03, b: 0.09, a: (smoke + 0.05).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.69, g: 0.53, b: 1.00, a: 0.58 * ga },
                D2D1_COLOR_F { r: 0.80, g: 0.68, b: 1.00, a: 0.90 * ga },
                D2D1_COLOR_F { r: 0.25, g: 0.16, b: 0.43, a: 0.94 * ga },
                D2D1_COLOR_F { r: 0.13, g: 0.09, b: 0.24, a: 0.96 * ga },
                D2D1_COLOR_F { r: 0.71, g: 0.54, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.95, g: 0.93, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.92, g: 0.89, b: 0.97, a: ga },
                D2D1_COLOR_F { r: 0.86, g: 0.78, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.83, g: 0.75, b: 1.00, a: ga },
                D2D1_COLOR_F { r: 0.16, g: 0.11, b: 0.29, a: 0.92 * ga },
            ),
            UiSkin::IvoryGold => (
                D2D1_COLOR_F { r: 0.99, g: 0.98, b: 0.95, a: (smoke + 0.08).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.93, g: 0.90, b: 0.84, a: (smoke + 0.10).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.71, g: 0.54, b: 0.24, a: 0.62 * ga },
                D2D1_COLOR_F { r: 0.78, g: 0.21, b: 0.32, a: 0.86 * ga },
                D2D1_COLOR_F { r: 1.00, g: 1.00, b: 0.98, a: 0.98 * ga },
                D2D1_COLOR_F { r: 0.95, g: 0.91, b: 0.85, a: 0.96 * ga },
                D2D1_COLOR_F { r: 0.77, g: 0.16, b: 0.28, a: ga },
                D2D1_COLOR_F { r: 0.12, g: 0.09, b: 0.11, a: ga },
                D2D1_COLOR_F { r: 0.16, g: 0.13, b: 0.14, a: ga },
                D2D1_COLOR_F { r: 0.64, g: 0.13, b: 0.24, a: ga },
                D2D1_COLOR_F { r: 0.64, g: 0.13, b: 0.24, a: ga },
                D2D1_COLOR_F { r: 0.95, g: 0.89, b: 0.81, a: 0.96 * ga },
            ),
            UiSkin::CrimsonObsidian => (
                D2D1_COLOR_F { r: 0.11, g: 0.05, b: 0.09, a: smoke * ga },
                D2D1_COLOR_F { r: 0.04, g: 0.03, b: 0.06, a: (smoke + 0.05).min(0.98) * ga },
                D2D1_COLOR_F { r: 0.91, g: 0.29, b: 0.41, a: 0.58 * ga },
                D2D1_COLOR_F { r: 1.00, g: 0.41, b: 0.54, a: 0.90 * ga },
                D2D1_COLOR_F { r: 0.33, g: 0.11, b: 0.19, a: 0.94 * ga },
                D2D1_COLOR_F { r: 0.17, g: 0.05, b: 0.10, a: 0.96 * ga },
                D2D1_COLOR_F { r: 1.00, g: 0.28, b: 0.41, a: ga },
                D2D1_COLOR_F { r: 0.98, g: 0.94, b: 0.95, a: ga },
                D2D1_COLOR_F { r: 0.95, g: 0.91, b: 0.93, a: ga },
                D2D1_COLOR_F { r: 1.00, g: 0.54, b: 0.64, a: ga },
                D2D1_COLOR_F { r: 1.00, g: 0.54, b: 0.64, a: ga },
                D2D1_COLOR_F { r: 0.21, g: 0.07, b: 0.12, a: 0.92 * ga },
            ),
        };

    fill_round_rect_vgrad(ctx, pv, rad, bg_t, bg_b);
    let Ok(br_acc) = (unsafe { ctx.CreateSolidColorBrush(&acc, None) }) else {
        return;
    };
    emblem::draw_star_divider(
        factory,
        ctx,
        pv.x + pv.w * 0.14,
        pv.x + pv.w * 0.86,
        pv.y + 1.0,
        0.0,
        crest_mid,
        &br_acc,
    );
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
    fill_round_rect(ctx, RectF::new(cx, py + 1.5, 1.6, 12.0), 0.8, acc);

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
        for (i, (label, is_star)) in rows.iter().enumerate() {
            let ry = div_y + 6.0 + i as f32 * 24.0;
            let row_r = RectF::new(pv.x + 8.0, ry, pv.w - 16.0, 21.0);
            if i == 0 {
                fill_round_rect_vgrad(ctx, row_r, 5.0, pill_t, pill_b);
                stroke_round_rect(ctx, row_r, 5.0, acc, 0.85);
                fill_round_rect(ctx, RectF::new(row_r.x + 1.5, row_r.y + 3.5, 2.0, row_r.h - 7.0), 1.0, acc);
            }
            draw_text(
                ctx,
                dwrite,
                fmt_micro,
                label,
                (row_r.x + 8.0, row_r.y + 3.0),
                row_r.w - 28.0,
                16.0,
                if i == 0 { idx_fg } else { txt_fg },
            );
            if *is_star {
                fill_sparkle_star4(
                    factory,
                    ctx,
                    row_r.x + row_r.w - 12.0,
                    row_r.y + row_r.h * 0.5,
                    4.6,
                    1.5,
                    badge_fg,
                );
                fill_sparkle_star4(
                    factory,
                    ctx,
                    row_r.x + row_r.w - 6.6,
                    row_r.y + row_r.h * 0.5 - 4.2,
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
        let mp_w = measure_w(c_fmt, c1) + if compact { 12.0 } else { 18.0 };
        let mp = RectF::new(pv.x + 8.0, div_y + if compact { 7.0 } else { 9.0 }, mp_w, pill_h);
        fill_round_rect_vgrad(ctx, mp, 6.0, pill_t, pill_b);
        stroke_round_rect(ctx, mp, 6.0, acc, 0.85);
        let ty = mp.y + if compact { 3.0 } else { 4.0 };
        draw_text_centered(ctx, dwrite, c_fmt, c1, mp, idx_fg);

        let gap_c = if compact { 6.0 } else { 12.0 };
        let mut cx_cur = mp.x + mp.w + gap_c;
        let w2 = measure_w(c_fmt, c2);
        draw_text(ctx, dwrite, c_fmt, c2, (cx_cur, ty), w2 + 8.0, 16.0, txt_fg);
        cx_cur += w2 + gap_c;

        let w3 = measure_w(c_fmt, c3);
        let right_lim = pv.x + pv.w - 10.0;
        if cx_cur + 18.0 < right_lim {
            draw_text(ctx, dwrite, c_fmt, c3, (cx_cur, ty), (right_lim - cx_cur).max(16.0), 16.0, badge_fg);
            let sx = (cx_cur + w3 + if compact { 5.0 } else { 7.0 }).min(right_lim - 6.0);
            let sy = ty + if compact { 7.0 } else { 8.0 };
            fill_sparkle_star4(factory, ctx, sx, sy, if compact { 3.6 } else { 4.6 }, if compact { 1.2 } else { 1.5 }, badge_fg);
            fill_sparkle_star4(factory, ctx, sx + 4.8, sy - 4.0, if compact { 1.7 } else { 2.1 }, 0.65, badge_fg);
            cx_cur = sx + if compact { 8.0 } else { 14.0 };
        }
        if !compact {
            let w4 = measure_w(c_fmt, c4);
            if cx_cur + w4 <= right_lim {
                draw_text(ctx, dwrite, c_fmt, c4, (cx_cur, ty), w4 + 8.0, 16.0, txt_fg);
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
