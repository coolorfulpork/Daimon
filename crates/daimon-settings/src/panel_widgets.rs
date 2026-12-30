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
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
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

/// Hand-crafted glass slider with glowing thumb and bouncing monospace value pill.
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

    let pill_w = 66.0 * s;
    let gap = 14.0 * s;
    let x0 = r.x;
    let x1 = (r.x + r.w - pill_w - gap).max(x0 + 40.0 * s);
    let cy = r.y + r.h * 0.5;

    let th2 = 4.0 * s;
    let track = RectF::new(x0, cy - th2 * 0.5, x1 - x0, th2);
    fill_round_rect(ctx, track, th2 * 0.5, fade(th.track, ga));

    let fill_x = x0 + (x1 - x0) * p;
    if fill_x > x0 + 0.5 {
        fill_round_rect_vgrad(
            ctx,
            RectF::new(x0, track.y, fill_x - x0, th2),
            th2 * 0.5,
            fade(th.accent_b, ga),
            fade(th.accent_a, ga),
        );
    }

    let thumb_r = 7.0 * s;
    let glow_r = thumb_r
        + if active {
            5.0
        } else if hovered {
            4.6
        } else {
            4.0
        } * s;
    let halo_col = D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: (if active { 0.26 } else { 0.16 }) * ga,
    };
    unsafe {
        if let Ok(br) = ctx.CreateSolidColorBrush(&halo_col, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: glow_r,
                    radiusY: glow_r,
                },
                &br,
            );
        }
    }
    soft_blob(
        ctx,
        (fill_x, cy + 2.0 * s),
        thumb_r * 1.5,
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.42 * ga },
        6,
    );
    let tr = thumb_r * if active { 1.12 } else { 1.0 };
    unsafe {
        if let Ok(br) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: ga }, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: tr,
                    radiusY: tr,
                },
                &br,
            );
        }
    }

    // Bouncing value pill
    let pill_h = 26.0 * s * pop_scale;
    let hw = pill_w * 0.5 * pop_scale;
    let pill_cx = r.x + r.w - pill_w * 0.5;
    let pill = RectF::new(pill_cx - hw, cy - pill_h * 0.5, hw * 2.0, pill_h);
    fill_round_rect(ctx, pill, 8.0 * s, fade(th.chip_bg, ga));
    stroke_round_rect(ctx, pill, 8.0 * s, fade(th.hair, ga), 1.0);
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
            let top_h = (r.h * 0.24).clamp(14.0, 92.0);
            if let Some(tg) = make_vgrad(
                ctx,
                r.y,
                r.y + top_h,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.99,
                    b: 1.0,
                    a: (if night { 0.095 } else { 0.34 }) * ga,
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

            // 2. Angled crystal diagonal specular band
            let stops = if night {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.22, color: D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: 0.085 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.36, color: D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: 0.015 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.62, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 0.96, g: 0.98, b: 1.0, a: 0.042 * ga } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                ]
            } else {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.24, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.38, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.06 * ga } },
                    D2D1_GRADIENT_STOP { position: 0.62, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 1.0, g: 0.98, b: 0.95, a: 0.14 * ga } },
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

    // Faceted wide-body, narrow-neck silhouette vertices (normalized to `r`)
    let body_outer = [
        pt(0.32, 0.255),
        pt(0.68, 0.255),
        pt(0.68, 0.330),
        pt(0.90, 0.435),
        pt(0.92, 0.805),
        pt(0.75, 0.960),
        pt(0.25, 0.960),
        pt(0.08, 0.805),
        pt(0.10, 0.435),
        pt(0.32, 0.330),
    ];
    let body_inner = [
        pt(0.135, 0.455),
        pt(0.33, 0.360),
        pt(0.67, 0.360),
        pt(0.865, 0.455),
        pt(0.885, 0.790),
        pt(0.735, 0.935),
        pt(0.265, 0.935),
        pt(0.115, 0.790),
    ];

    unsafe {
        // 1. Soft crimson ambient glow behind jar base
        let aura_c = pt(0.50, 0.70);
        let aura_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.14,
                    b: 0.28,
                    a: if online { 0.38 * ga } else { 0.10 * ga },
                },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            },
        ];
        if let Some(a) = emblem::make_radial_aura(rt, aura_c, r.w * 0.62, &aura_stops) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: aura_c,
                    radiusX: r.w * 0.60,
                    radiusY: r.h * 0.36,
                },
                &a,
            );
        }

        // 2. Translucent glass vessel back tint
        fill_poly(&body_outer, D2D1_COLOR_F { r: 0.80, g: 0.86, b: 0.94, a: (if th.night { 0.075 } else { 0.20 }) * ga });
        // Subtle back-wall crystal facets (behind liquid)
        let back_col = D2D1_COLOR_F { r: 0.90, g: 0.94, b: 1.0, a: 0.14 * ga };
        draw_line_c(pt(0.10, 0.435), pt(0.50, 0.50), back_col, 0.75);
        draw_line_c(pt(0.90, 0.435), pt(0.50, 0.50), back_col, 0.75);
        draw_line_c(pt(0.50, 0.36), pt(0.50, 0.93), back_col, 0.7);
        draw_line_c(pt(0.25, 0.96), pt(0.50, 0.82), back_col, 0.75);
        draw_line_c(pt(0.75, 0.96), pt(0.50, 0.82), back_col, 0.75);

        // 3. Clipped crystal-clear volumetric ruby liquid inside faceted cavity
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
            let liq_top_y = r.y + r.h * (0.93 - clamped * 0.52);
            let slosh = if online { (phase * 1.9).sin() * 1.8 } else { 0.0 };
            let liq_rect = D2D_RECT_F {
                left: r.x + r.w * 0.08,
                top: liq_top_y + slosh,
                right: r.x + r.w * 0.92,
                bottom: r.y + r.h * 0.96,
            };
            if let Some(lg) = make_vgrad(
                ctx,
                liq_rect.top,
                liq_rect.bottom,
                D2D1_COLOR_F { r: 0.90, g: 0.16, b: 0.25, a: 0.78 * ga },
                D2D1_COLOR_F { r: 0.42, g: 0.04, b: 0.10, a: 0.94 * ga },
            ) {
                ctx.FillRectangle(&liq_rect, &lg);
            }

            // Inner glowing ruby refraction core
            let core_c = D2D_POINT_2F {
                x: r.x + r.w * 0.50,
                y: (liq_rect.top + liq_rect.bottom) * 0.54,
            };
            let core_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.00, g: 0.28, b: 0.36, a: 0.62 * ga } },
                D2D1_GRADIENT_STOP { position: 0.65, color: D2D1_COLOR_F { r: 0.78, g: 0.08, b: 0.16, a: 0.24 * ga } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.30, g: 0.02, b: 0.06, a: 0.0 } },
            ];
            if let Some(cg) = emblem::make_radial_aura(rt, core_c, r.w * 0.38, &core_stops) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: core_c,
                        radiusX: r.w * 0.38,
                        radiusY: (liq_rect.bottom - liq_rect.top).max(12.0) * 0.58,
                    },
                    &cg,
                );
            }

            // Subtle faceted internal liquid refraction triangles
            fill_poly(
                &[pt(0.50, 0.52), pt(0.24, 0.70), pt(0.45, 0.90)],
                D2D1_COLOR_F { r: 1.0, g: 0.35, b: 0.44, a: 0.11 * ga },
            );
            fill_poly(
                &[pt(0.50, 0.52), pt(0.76, 0.70), pt(0.55, 0.90)],
                D2D1_COLOR_F { r: 0.18, g: 0.01, b: 0.04, a: 0.16 * ga },
            );

            // 3D perspective liquid surface ellipse + crisp glowing meniscus rim
            let men_c = D2D_POINT_2F { x: r.x + r.w * 0.50, y: liq_top_y + slosh };
            let men_e = D2D1_ELLIPSE {
                point: men_c,
                radiusX: r.w * 0.41,
                radiusY: r.h * 0.044,
            };
            if let Ok(mb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.00, g: 0.32, b: 0.40, a: 0.86 * ga }, None) {
                ctx.FillEllipse(&men_e, &mb);
            }
            if let Ok(mr) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.00, g: 0.74, b: 0.80, a: 0.92 * ga }, None) {
                ctx.DrawEllipse(&men_e, &mr, 1.05, None);
            }

            // Rising translucent micro-bubbles when online
            if online {
                if let Ok(bb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 0.88, b: 0.92, a: 0.62 * ga }, None) {
                    let span = (liq_rect.bottom - liq_rect.top - 10.0).max(8.0);
                    for i in 0..5 {
                        let fi = i as f32;
                        let prog = ((phase * (0.24 + fi * 0.05) + fi * 0.19) % 1.0).clamp(0.0, 1.0);
                        let bx = r.x + r.w * (0.26 + fi * 0.12) + (phase * 1.6 + fi).sin() * 2.2;
                        let by = liq_rect.bottom - 6.0 - prog * span;
                        let br_r = 1.1 + (i % 3) as f32 * 0.55;
                        ctx.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx, y: by }, radiusX: br_r, radiusY: br_r }, &bb);
                    }
                }
            }

            ctx.PopLayer();
            ManuallyDrop::drop(&mut lp.geometricMask);
            ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        // 4. Front-wall crystal facet planes (subtle glossy highlights & refractions)
        fill_poly(&[pt(0.10, 0.435), pt(0.32, 0.330), pt(0.50, 0.455), pt(0.24, 0.560)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.095 * ga });
        fill_poly(&[pt(0.90, 0.435), pt(0.68, 0.330), pt(0.50, 0.455), pt(0.76, 0.560)], D2D1_COLOR_F { r: 0.85, g: 0.90, b: 1.0, a: 0.055 * ga });
        fill_poly(&[pt(0.08, 0.805), pt(0.24, 0.560), pt(0.50, 0.720), pt(0.25, 0.960)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.045 * ga });
        fill_poly(&[pt(0.25, 0.960), pt(0.50, 0.895), pt(0.75, 0.960)], D2D1_COLOR_F { r: 1.0, g: 0.96, b: 0.98, a: 0.16 * ga });

        // 5. Front diamond/triangle crystal lattice ridges
        let edge_col = D2D1_COLOR_F { r: 0.92, g: 0.96, b: 1.0, a: (if th.night { 0.46 } else { 0.62 }) * ga };
        let soft_edge = D2D1_COLOR_F { r: 0.88, g: 0.94, b: 1.0, a: (if th.night { 0.30 } else { 0.44 }) * ga };
        let lattice: &[(f32, f32, f32, f32)] = &[
            (0.32, 0.330, 0.50, 0.455), (0.68, 0.330, 0.50, 0.455),
            (0.10, 0.435, 0.50, 0.455), (0.90, 0.435, 0.50, 0.455),
            (0.10, 0.435, 0.24, 0.560), (0.90, 0.435, 0.76, 0.560),
            (0.50, 0.455, 0.24, 0.560), (0.50, 0.455, 0.76, 0.560),
            (0.24, 0.560, 0.76, 0.560),
            (0.08, 0.805, 0.24, 0.560), (0.92, 0.805, 0.76, 0.560),
            (0.24, 0.560, 0.50, 0.720), (0.76, 0.560, 0.50, 0.720),
            (0.08, 0.805, 0.50, 0.720), (0.92, 0.805, 0.50, 0.720),
            (0.25, 0.960, 0.50, 0.720), (0.75, 0.960, 0.50, 0.720),
            (0.25, 0.960, 0.24, 0.560), (0.75, 0.960, 0.76, 0.560),
            (0.25, 0.960, 0.50, 0.895), (0.75, 0.960, 0.50, 0.895),
            (0.32, 0.295, 0.68, 0.295), (0.32, 0.330, 0.68, 0.330),
        ];
        for &(x0, y0, x1, y1) in lattice {
            draw_line_c(pt(x0, y0), pt(x1, y1), soft_edge, 0.85);
        }

        // Prismatic rainbow dispersion glints on 4 key front facet edges
        draw_prism_line(pt(0.24, 0.560), pt(0.50, 0.455), 1.35, ga);
        draw_prism_line(pt(0.10, 0.435), pt(0.24, 0.560), 1.25, ga * 0.9);
        draw_prism_line(pt(0.76, 0.560), pt(0.90, 0.435), 1.25, ga * 0.85);
        draw_prism_line(pt(0.50, 0.720), pt(0.76, 0.560), 1.20, ga * 0.75);

        // Crisp outer crystal silhouette stroke
        for w in body_outer.windows(2) {
            draw_line_c(w[0], w[1], edge_col, 1.3);
        }
        draw_line_c(body_outer[body_outer.len() - 1], body_outer[0], edge_col, 1.3);

        // 6. Beveled narrow bottle neck collar lip
        fill_poly(&[pt(0.27, 0.228), pt(0.73, 0.228), pt(0.70, 0.262), pt(0.30, 0.262)], D2D1_COLOR_F { r: 0.34, g: 0.38, b: 0.44, a: 0.88 * ga });
        draw_line_c(pt(0.27, 0.228), pt(0.73, 0.228), D2D1_COLOR_F { r: 0.90, g: 0.94, b: 1.0, a: 0.78 * ga }, 1.1);
        draw_line_c(pt(0.30, 0.262), pt(0.70, 0.262), D2D1_COLOR_F { r: 0.16, g: 0.18, b: 0.24, a: 0.90 * ga }, 1.0);

        // 7. Wide dark-obsidian diamond-cut faceted crystal stopper
        let stop_outline = [
            pt(0.30, 0.035), pt(0.70, 0.035), pt(0.84, 0.115),
            pt(0.70, 0.205), pt(0.30, 0.205), pt(0.16, 0.115),
        ];
        fill_poly(&stop_outline, D2D1_COLOR_F { r: 0.14, g: 0.16, b: 0.21, a: 0.97 * ga });
        // Faceted crown highlights (mimicking cut obsidian jewel)
        fill_poly(&[pt(0.30, 0.035), pt(0.50, 0.035), pt(0.41, 0.115), pt(0.16, 0.115)], D2D1_COLOR_F { r: 0.56, g: 0.62, b: 0.72, a: 0.62 * ga });
        fill_poly(&[pt(0.50, 0.035), pt(0.70, 0.035), pt(0.59, 0.115), pt(0.41, 0.115)], D2D1_COLOR_F { r: 0.34, g: 0.38, b: 0.46, a: 0.68 * ga });
        fill_poly(&[pt(0.70, 0.035), pt(0.84, 0.115), pt(0.59, 0.115)], D2D1_COLOR_F { r: 0.18, g: 0.21, b: 0.27, a: 0.75 * ga });
        fill_poly(&[pt(0.16, 0.115), pt(0.41, 0.115), pt(0.30, 0.205)], D2D1_COLOR_F { r: 0.24, g: 0.27, b: 0.34, a: 0.80 * ga });
        fill_poly(&[pt(0.41, 0.115), pt(0.59, 0.115), pt(0.50, 0.205)], D2D1_COLOR_F { r: 0.08, g: 0.10, b: 0.14, a: 0.88 * ga });
        fill_poly(&[pt(0.59, 0.115), pt(0.84, 0.115), pt(0.70, 0.205)], D2D1_COLOR_F { r: 0.28, g: 0.32, b: 0.40, a: 0.76 * ga });
        // Stopper facet strokes
        let stop_hi = D2D1_COLOR_F { r: 0.78, g: 0.84, b: 0.94, a: 0.60 * ga };
        for w in stop_outline.windows(2) {
            draw_line_c(w[0], w[1], stop_hi, 1.0);
        }
        draw_line_c(stop_outline[stop_outline.len() - 1], stop_outline[0], stop_hi, 1.0);
        draw_line_c(pt(0.16, 0.115), pt(0.84, 0.115), D2D1_COLOR_F { r: 0.90, g: 0.94, b: 1.0, a: 0.42 * ga }, 0.8);
        draw_line_c(pt(0.30, 0.035), pt(0.41, 0.115), stop_hi, 0.7);
        draw_line_c(pt(0.70, 0.035), pt(0.59, 0.115), stop_hi, 0.7);
        draw_line_c(pt(0.41, 0.115), pt(0.50, 0.205), stop_hi, 0.7);
        draw_line_c(pt(0.59, 0.115), pt(0.50, 0.205), stop_hi, 0.7);

        // 8. Clean 35 MB gold reference tick neatly beside the crystal body
        let mark_y = r.y + r.h * (0.93 - (35.0 / 50.0) * 0.52);
        if let Ok(br_mark) = ctx.CreateSolidColorBrush(&fade(th.gold, ga * 0.88), None) {
            ctx.DrawLine(
                D2D_POINT_2F { x: r.x + r.w * 0.90, y: mark_y },
                D2D_POINT_2F { x: r.x + r.w * 1.02, y: mark_y },
                &br_mark,
                1.25,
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

    let py = pv.y + if compact { 6.0 } else { 8.0 };
    let pre_txt = if compact { "daimon" } else { "daimon · 栖月灵徽" };
    draw_text(
        ctx,
        dwrite,
        if compact { fmt_micro } else { fmt_small },
        pre_txt,
        (pv.x + 10.0, py),
        pv.w - 46.0,
        18.0,
        pre_fg,
    );
    let cx = pv.x + if compact { 49.0 } else { 112.0 };
    fill_round_rect(ctx, RectF::new(cx, py + 1.5, 1.5, 12.0), 0.75, acc);

    let br_rect = RectF::new(pv.x + pv.w - 28.0, py, 19.0, 14.0);
    fill_round_rect(ctx, br_rect, 4.0, badge_bg);
    draw_text_centered(ctx, dwrite, fmt_micro, "中", br_rect, badge_fg);

    let div_y = pv.y + if compact { 24.0 } else { 28.0 };
    emblem::draw_star_divider(factory, ctx, pv.x + 9.0, pv.x + pv.w - 9.0, div_y, 1.8, border, &br_acc);

    if vertical {
        let rows = [
            ("1.守护与锋芒并行", false),
            ("2.暗影微光", false),
            ("3.双生之刃", true),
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
        let mp_w = if compact { 46.0 } else { 108.0 };
        let mp = RectF::new(pv.x + 8.0, div_y + if compact { 7.0 } else { 9.0 }, mp_w, if compact { 20.0 } else { 24.0 });
        fill_round_rect_vgrad(ctx, mp, 6.0, pill_t, pill_b);
        stroke_round_rect(ctx, mp, 6.0, acc, 0.85);
        let c_fmt = if compact { fmt_micro } else { fmt_small };
        let ty = mp.y + if compact { 3.0 } else { 3.5 };
        draw_text_centered(
            ctx,
            dwrite,
            c_fmt,
            if compact { "1.守护" } else { "1.守护与锋芒并行" },
            mp,
            idx_fg,
        );
        let x2 = mp.x + mp.w + if compact { 5.0 } else { 10.0 };
        draw_text(
            ctx,
            dwrite,
            c_fmt,
            if compact { "2.微光" } else { "2.暗影微光" },
            (x2, ty),
            68.0,
            16.0,
            txt_fg,
        );
        let x3 = x2 + if compact { 36.0 } else { 70.0 };
        let txt3 = if compact { "3.刃" } else { "3.双生之刃" };
        draw_text(
            ctx,
            dwrite,
            c_fmt,
            txt3,
            (x3, ty),
            (pv.x + pv.w - 22.0 - x3).max(18.0),
            16.0,
            if compact { txt_fg } else { badge_fg },
        );
        let sx = (x3 + if compact { 24.0 } else { 62.0 }).min(pv.x + pv.w - 14.0);
        let sy = ty + if compact { 7.0 } else { 8.0 };
        fill_sparkle_star4(factory, ctx, sx, sy, if compact { 3.8 } else { 4.8 }, if compact { 1.2 } else { 1.5 }, badge_fg);
        fill_sparkle_star4(factory, ctx, sx + 5.0, sy - 4.2, if compact { 1.8 } else { 2.2 }, 0.65, badge_fg);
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
