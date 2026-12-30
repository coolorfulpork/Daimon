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
                // Chromatic cyan (left) & crimson/amber (right) edge glints
                let rt: &ID2D1RenderTarget = ctx;
                let stops_disp = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.48, g: 0.88, b: 1.0, a: 0.52 * clear * ga } },
                    D2D1_GRADIENT_STOP { position: 0.22, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 0.46, b: 0.58, a: 0.48 * clear * ga } },
                ];
                if let Ok(col) = rt.CreateGradientStopCollection(&stops_disp, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: lens.x, y: cy },
                        endPoint: D2D_POINT_2F { x: lens.x + lens.w, y: cy },
                    };
                    if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                        ctx.DrawRoundedRectangle(&lens.rounded(lr), &br, 2.0 * s, None);
                    }
                }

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

/// 3D faceted crystal glass decanter with obsidian diamond stopper, theme-aware
/// optical refraction (champagne smoked showcase niche + dark bronze contours on
/// `IvoryGold`, deep obsidian alcove on dark themes), volumetric ruby liquid,
/// prismatic dispersion glints, and graduated `35M` budget scale tick.
#[allow(clippy::too_many_arguments)]
pub fn draw_crimson_glass_vial(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt_scale: &IDWriteTextFormat,
    r: RectF,
    fill_ratio: f32,
    phase: f32,
    online: bool,
    th: &PanelTheme,
    ga: f32,
) {
    let rt: &ID2D1RenderTarget = ctx;
    let light_bg = !th.night;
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
        let stops = if light_bg {
            [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.14, g: 0.44, b: 0.88, a: 0.90 * alpha } },
                D2D1_GRADIENT_STOP { position: 0.36, color: D2D1_COLOR_F { r: 0.10, g: 0.68, b: 0.62, a: 0.84 * alpha } },
                D2D1_GRADIENT_STOP { position: 0.68, color: D2D1_COLOR_F { r: 0.88, g: 0.56, b: 0.10, a: 0.90 * alpha } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.78, g: 0.18, b: 0.56, a: 0.88 * alpha } },
            ]
        } else {
            [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.62, g: 0.92, b: 1.00, a: 0.86 * alpha } },
                D2D1_GRADIENT_STOP { position: 0.36, color: D2D1_COLOR_F { r: 1.00, g: 1.00, b: 1.00, a: 0.96 * alpha } },
                D2D1_GRADIENT_STOP { position: 0.68, color: D2D1_COLOR_F { r: 1.00, g: 0.82, b: 0.50, a: 0.86 * alpha } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.96, g: 0.46, b: 0.84, a: 0.82 * alpha } },
            ]
        };
        if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b };
            if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                ctx.DrawLine(a, b, &br, w, None);
            }
        }
    };

    // Sculpted recessed showcase niche so the crystal decanter pops on BOTH light ivory & dark obsidian
    let niche = RectF::new(r.x - 4.0, r.y + 2.0, r.w + 8.0, r.h - 2.0);
    if light_bg {
        fill_round_rect_vgrad(
            ctx,
            niche,
            14.0,
            D2D1_COLOR_F { r: 0.855, g: 0.804, b: 0.722, a: 0.56 * ga },
            D2D1_COLOR_F { r: 0.753, g: 0.690, b: 0.588, a: 0.68 * ga },
        );
        stroke_round_rect(
            ctx,
            niche,
            14.0,
            D2D1_COLOR_F { r: 0.573, g: 0.416, b: 0.180, a: 0.44 * ga },
            1.0,
        );
    } else {
        fill_round_rect_vgrad(
            ctx,
            niche,
            14.0,
            D2D1_COLOR_F { r: 0.02, g: 0.01, b: 0.02, a: 0.44 * ga },
            D2D1_COLOR_F { r: 0.07, g: 0.02, b: 0.04, a: 0.52 * ga },
        );
        stroke_round_rect(
            ctx,
            niche,
            14.0,
            D2D1_COLOR_F { r: 1.0, g: 0.84, b: 0.86, a: 0.10 * ga },
            0.9,
        );
    }

    // Wide, squat luxury crystal decanter proportions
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
        // 1. Floor pedestal shadow + ruby ambient aura
        let base_c = pt(0.50, 0.952);
        soft_blob(
            ctx,
            (base_c.x, base_c.y),
            r.w * 0.42,
            D2D1_COLOR_F { r: 0.06, g: 0.03, b: 0.02, a: (if light_bg { 0.30 } else { 0.56 }) * ga },
            6,
        );
        let aura_c = pt(0.50, 0.74);
        let aura_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 0.80,
                    g: 0.06,
                    b: 0.14,
                    a: if online { (if light_bg { 0.24 } else { 0.48 }) * ga } else { 0.06 * ga },
                },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            },
        ];
        if let Some(a) = emblem::make_radial_aura(rt, aura_c, r.w * 0.52, &aura_stops) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: aura_c,
                    radiusX: r.w * 0.48,
                    radiusY: r.h * 0.30,
                },
                &a,
            );
        }

        // 2. Crystal body back tint + thick glass side strips (smoked bronze on IvoryGold!)
        if light_bg {
            fill_poly(&body_outer, D2D1_COLOR_F { r: 0.98, g: 0.96, b: 0.93, a: 0.54 * ga });
            fill_poly(&[pt(0.128, 0.460), pt(0.155, 0.478), pt(0.138, 0.688), pt(0.104, 0.695)], D2D1_COLOR_F { r: 0.32, g: 0.25, b: 0.20, a: 0.24 * ga });
            fill_poly(&[pt(0.872, 0.460), pt(0.845, 0.478), pt(0.862, 0.688), pt(0.896, 0.695)], D2D1_COLOR_F { r: 0.32, g: 0.25, b: 0.20, a: 0.28 * ga });
            fill_poly(&[pt(0.162, 0.840), pt(0.342, 0.916), pt(0.658, 0.916), pt(0.838, 0.840), pt(0.675, 0.955), pt(0.325, 0.955)], D2D1_COLOR_F { r: 0.25, g: 0.19, b: 0.15, a: 0.28 * ga });
        } else {
            fill_poly(&body_outer, D2D1_COLOR_F { r: 0.80, g: 0.88, b: 0.96, a: 0.08 * ga });
            fill_poly(&[pt(0.128, 0.460), pt(0.155, 0.478), pt(0.138, 0.688), pt(0.104, 0.695)], D2D1_COLOR_F { r: 0.95, g: 0.98, b: 1.0, a: 0.26 * ga });
            fill_poly(&[pt(0.872, 0.460), pt(0.845, 0.478), pt(0.862, 0.688), pt(0.896, 0.695)], D2D1_COLOR_F { r: 0.85, g: 0.92, b: 1.0, a: 0.18 * ga });
            fill_poly(&[pt(0.162, 0.840), pt(0.342, 0.916), pt(0.658, 0.916), pt(0.838, 0.840), pt(0.675, 0.955), pt(0.325, 0.955)], D2D1_COLOR_F { r: 0.88, g: 0.92, b: 0.98, a: 0.28 * ga });
        }

        // Subtle back-wall crystal facets
        let back_col = if light_bg {
            D2D1_COLOR_F { r: 0.30, g: 0.22, b: 0.16, a: 0.26 * ga }
        } else {
            D2D1_COLOR_F { r: 0.90, g: 0.95, b: 1.0, a: 0.15 * ga }
        };
        draw_line_c(pt(0.240, 0.378), pt(0.500, 0.505), back_col, 0.8);
        draw_line_c(pt(0.760, 0.378), pt(0.500, 0.505), back_col, 0.8);
        draw_line_c(pt(0.500, 0.340), pt(0.500, 0.915), back_col, 0.75);
        draw_line_c(pt(0.325, 0.955), pt(0.500, 0.810), back_col, 0.8);
        draw_line_c(pt(0.675, 0.955), pt(0.500, 0.810), back_col, 0.8);

        // 3. Clipped jewel-clear volumetric arterial-ruby liquid inside faceted cavity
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
            let (liq_top_c, liq_bot_c) = if light_bg {
                (
                    D2D1_COLOR_F { r: 0.706, g: 0.047, b: 0.125, a: 0.90 * ga }, // #B40C20
                    D2D1_COLOR_F { r: 0.282, g: 0.012, b: 0.043, a: 0.98 * ga }, // #48030B
                )
            } else {
                (
                    D2D1_COLOR_F { r: 0.800, g: 0.055, b: 0.141, a: 0.88 * ga }, // #CC0E24
                    D2D1_COLOR_F { r: 0.275, g: 0.008, b: 0.039, a: 0.98 * ga }, // #46020A
                )
            };
            if let Some(lg) = make_vgrad(ctx, liq_rect.top, liq_rect.bottom, liq_top_c, liq_bot_c) {
                ctx.FillRectangle(&liq_rect, &lg);
            }

            // Deep wine edges + glowing blood-ruby caustics core
            let core_c = D2D_POINT_2F {
                x: r.x + r.w * 0.50,
                y: (liq_rect.top + liq_rect.bottom) * 0.52,
            };
            let core_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.96, g: 0.18, b: 0.26, a: 0.64 * ga } },
                D2D1_GRADIENT_STOP { position: 0.62, color: D2D1_COLOR_F { r: 0.64, g: 0.04, b: 0.10, a: 0.28 * ga } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.20, g: 0.01, b: 0.03, a: 0.0 } },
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
            fill_poly(&[pt(0.50, 0.52), pt(0.24, 0.69), pt(0.46, 0.90)], D2D1_COLOR_F { r: 1.0, g: 0.26, b: 0.34, a: 0.18 * ga });
            fill_poly(&[pt(0.50, 0.52), pt(0.76, 0.69), pt(0.54, 0.90)], D2D1_COLOR_F { r: 0.12, g: 0.00, b: 0.02, a: 0.28 * ga });
            fill_poly(&[pt(0.14, 0.69), pt(0.32, 0.91), pt(0.20, 0.82)], D2D1_COLOR_F { r: 0.92, g: 0.16, b: 0.22, a: 0.24 * ga });

            // 3D perspective meniscus ellipse + bright rose-ivory rim
            let men_c = D2D_POINT_2F { x: r.x + r.w * 0.50, y: liq_top_y + slosh };
            let men_e = D2D1_ELLIPSE {
                point: men_c,
                radiusX: r.w * 0.36,
                radiusY: r.h * 0.044,
            };
            if let Ok(mb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.94, g: 0.16, b: 0.24, a: 0.90 * ga }, None) {
                ctx.FillEllipse(&men_e, &mb);
            }
            if let Ok(mr) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.00, g: 0.91, b: 0.925, a: 0.96 * ga }, None) {
                ctx.DrawEllipse(&men_e, &mr, 1.25, None);
            }

            // Rising translucent micro-bubbles when online
            if online {
                if let Ok(bb) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 0.92, b: 0.94, a: 0.66 * ga }, None) {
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
        fill_poly(&[pt(0.35, 0.916), pt(0.50, 0.948), pt(0.65, 0.916)], D2D1_COLOR_F { r: 0.84, g: 0.10, b: 0.20, a: if online { 0.48 * ga } else { 0.12 * ga } });

        // 4. Front-wall cut-crystal triangular facet planes
        let fac_hi = if light_bg { 0.26 } else { 0.145 };
        fill_poly(&[pt(0.240, 0.378), pt(0.408, 0.322), pt(0.500, 0.455), pt(0.265, 0.535)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: fac_hi * ga });
        fill_poly(&[pt(0.760, 0.378), pt(0.592, 0.322), pt(0.500, 0.455), pt(0.735, 0.535)], if light_bg { D2D1_COLOR_F { r: 0.24, g: 0.18, b: 0.14, a: 0.08 * ga } } else { D2D1_COLOR_F { r: 0.86, g: 0.92, b: 1.0, a: 0.075 * ga } });
        fill_poly(&[pt(0.128, 0.460), pt(0.240, 0.378), pt(0.265, 0.535)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (fac_hi * 1.15).min(0.42) * ga });
        fill_poly(&[pt(0.265, 0.535), pt(0.500, 0.455), pt(0.735, 0.535), pt(0.500, 0.695)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: (if light_bg { 0.10 } else { 0.055 }) * ga });
        fill_poly(&[pt(0.104, 0.695), pt(0.265, 0.535), pt(0.500, 0.695), pt(0.162, 0.840)], D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.06 * ga });
        fill_poly(&[pt(0.325, 0.955), pt(0.500, 0.885), pt(0.675, 0.955)], D2D1_COLOR_F { r: 1.0, g: 0.98, b: 1.0, a: (if light_bg { 0.34 } else { 0.22 }) * ga });

        // 5. Front diamond/triangle crystal lattice ridges (dual-tone bronze + catchlight on IvoryGold)
        let edge_col = if light_bg {
            D2D1_COLOR_F { r: 0.227, g: 0.173, b: 0.133, a: 0.84 * ga } // #3A2C22
        } else {
            D2D1_COLOR_F { r: 0.92, g: 0.96, b: 1.0, a: 0.62 * ga }
        };
        let soft_edge = if light_bg {
            D2D1_COLOR_F { r: 0.282, g: 0.212, b: 0.157, a: 0.54 * ga } // #483628
        } else {
            D2D1_COLOR_F { r: 0.88, g: 0.94, b: 1.0, a: 0.38 * ga }
        };
        let catchlight = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.82 * ga };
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
            let a = pt(x0, y0);
            let b = pt(x1, y1);
            if light_bg {
                draw_line_c(
                    D2D_POINT_2F { x: a.x + 0.9, y: a.y - 0.7 },
                    D2D_POINT_2F { x: b.x + 0.9, y: b.y - 0.7 },
                    catchlight,
                    0.85,
                );
            }
            draw_line_c(a, b, soft_edge, if light_bg { 1.0 } else { 0.85 });
        }

        // Prismatic rainbow dispersion glints on 5 key cut-crystal ridges
        draw_prism_line(pt(0.265, 0.535), pt(0.500, 0.455), 1.6, ga);
        draw_prism_line(pt(0.128, 0.460), pt(0.265, 0.535), 1.45, ga * 0.92);
        draw_prism_line(pt(0.735, 0.535), pt(0.872, 0.460), 1.4, ga * 0.88);
        draw_prism_line(pt(0.500, 0.695), pt(0.735, 0.535), 1.35, ga * 0.84);
        draw_prism_line(pt(0.500, 0.885), pt(0.838, 0.840), 1.3, ga * 0.80);

        // Crisp outer crystal silhouette stroke
        let outer_w = if light_bg { 1.55 } else { 1.35 };
        for w in body_outer.windows(2) {
            draw_line_c(w[0], w[1], edge_col, outer_w);
        }
        draw_line_c(body_outer[body_outer.len() - 1], body_outer[0], edge_col, outer_w);

        // 6. Slender flared crystal neck collar lip
        fill_poly(&[pt(0.375, 0.214), pt(0.625, 0.214), pt(0.602, 0.246), pt(0.398, 0.246)], D2D1_COLOR_F { r: 0.36, g: 0.40, b: 0.48, a: 0.92 * ga });
        draw_line_c(pt(0.375, 0.214), pt(0.625, 0.214), D2D1_COLOR_F { r: 0.94, g: 0.97, b: 1.0, a: 0.88 * ga }, 1.15);
        draw_line_c(pt(0.398, 0.246), pt(0.602, 0.246), D2D1_COLOR_F { r: 0.14, g: 0.15, b: 0.20, a: 0.94 * ga }, 1.05);

        // 7. Glossy black-obsidian diamond-cut faceted crystal stopper
        let stop_outline = [
            pt(0.375, 0.042), pt(0.625, 0.042), pt(0.715, 0.112),
            pt(0.618, 0.194), pt(0.382, 0.194), pt(0.285, 0.112),
        ];
        fill_poly(&stop_outline, D2D1_COLOR_F { r: 0.09, g: 0.10, b: 0.14, a: 0.98 * ga });
        fill_poly(&[pt(0.375, 0.042), pt(0.500, 0.042), pt(0.435, 0.112), pt(0.285, 0.112)], D2D1_COLOR_F { r: 0.58, g: 0.64, b: 0.74, a: 0.74 * ga });
        fill_poly(&[pt(0.500, 0.042), pt(0.625, 0.042), pt(0.565, 0.112), pt(0.435, 0.112)], D2D1_COLOR_F { r: 0.34, g: 0.39, b: 0.48, a: 0.76 * ga });
        fill_poly(&[pt(0.625, 0.042), pt(0.715, 0.112), pt(0.565, 0.112)], D2D1_COLOR_F { r: 0.16, g: 0.19, b: 0.26, a: 0.84 * ga });
        fill_poly(&[pt(0.285, 0.112), pt(0.435, 0.112), pt(0.382, 0.194)], D2D1_COLOR_F { r: 0.22, g: 0.26, b: 0.34, a: 0.86 * ga });
        fill_poly(&[pt(0.435, 0.112), pt(0.565, 0.112), pt(0.500, 0.194)], D2D1_COLOR_F { r: 0.06, g: 0.08, b: 0.12, a: 0.92 * ga });
        fill_poly(&[pt(0.565, 0.112), pt(0.715, 0.112), pt(0.618, 0.194)], D2D1_COLOR_F { r: 0.26, g: 0.30, b: 0.40, a: 0.80 * ga });
        let stop_hi = D2D1_COLOR_F { r: 0.84, g: 0.88, b: 0.96, a: 0.72 * ga };
        for w in stop_outline.windows(2) {
            draw_line_c(w[0], w[1], stop_hi, 1.0);
        }
        draw_line_c(stop_outline[stop_outline.len() - 1], stop_outline[0], stop_hi, 1.0);
        draw_line_c(pt(0.285, 0.112), pt(0.715, 0.112), D2D1_COLOR_F { r: 0.92, g: 0.96, b: 1.0, a: 0.50 * ga }, 0.8);
        draw_line_c(pt(0.375, 0.042), pt(0.435, 0.112), stop_hi, 0.7);
        draw_line_c(pt(0.625, 0.042), pt(0.565, 0.112), stop_hi, 0.7);
        draw_line_c(pt(0.435, 0.112), pt(0.500, 0.194), stop_hi, 0.7);
        draw_line_c(pt(0.565, 0.112), pt(0.500, 0.194), stop_hi, 0.7);

        // 8. Graduated 35 MB gold reference tick + `35M` micro-label & 0M base tick
        let tick_col = if light_bg {
            D2D1_COLOR_F { r: 0.541, g: 0.361, b: 0.078, a: 0.95 * ga } // #8A5C14
        } else {
            fade(th.gold, ga * 0.94)
        };
        let mark_y = r.y + r.h * (0.90 - (35.0 / 50.0) * 0.44);
        let base_y = r.y + r.h * 0.90;
        draw_line_c(
            D2D_POINT_2F { x: r.x + r.w * 0.885, y: mark_y },
            D2D_POINT_2F { x: r.x + r.w * 0.965, y: mark_y },
            tick_col,
            1.4,
        );
        draw_line_c(
            D2D_POINT_2F { x: r.x + r.w * 0.875, y: base_y },
            D2D_POINT_2F { x: r.x + r.w * 0.935, y: base_y },
            fade(tick_col, 0.60),
            1.0,
        );
        draw_text(
            ctx,
            dwrite,
            fmt_scale,
            "35M",
            (r.x + r.w * 0.815, mark_y - 14.5),
            34.0,
            14.0,
            tick_col,
        );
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
                D2D1_COLOR_F { r: 0.05, g: 0.025, b: 0.035, a: smoke * ga },
                D2D1_COLOR_F { r: 0.02, g: 0.012, b: 0.018, a: (smoke + 0.06).min(0.99) * ga },
                D2D1_COLOR_F { r: 0.84, g: 0.12, b: 0.22, a: 0.60 * ga },
                D2D1_COLOR_F { r: 0.94, g: 0.16, b: 0.26, a: 0.92 * ga },
                D2D1_COLOR_F { r: 0.24, g: 0.04, b: 0.07, a: 0.96 * ga },
                D2D1_COLOR_F { r: 0.11, g: 0.02, b: 0.035, a: 0.98 * ga },
                D2D1_COLOR_F { r: 0.90, g: 0.12, b: 0.22, a: ga },
                D2D1_COLOR_F { r: 0.98, g: 0.94, b: 0.95, a: ga },
                D2D1_COLOR_F { r: 0.95, g: 0.91, b: 0.92, a: ga },
                D2D1_COLOR_F { r: 0.96, g: 0.34, b: 0.42, a: ga },
                D2D1_COLOR_F { r: 0.96, g: 0.34, b: 0.42, a: ga },
                D2D1_COLOR_F { r: 0.18, g: 0.03, b: 0.05, a: 0.94 * ga },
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
