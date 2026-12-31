// SPDX-License-Identifier: Apache-2.0
//! Shared Direct2D atmospheric and divider primitives for `daimon-settings`.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1Factory, ID2D1RadialGradientBrush, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
};

#[allow(dead_code)]
pub fn make_radial_aura(
    rt: &ID2D1RenderTarget,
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

pub fn fill_diamond(
    factory: &ID2D1Factory,
    rt: &ID2D1RenderTarget,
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
    let Ok(br) = windows::core::Interface::cast::<ID2D1Brush>(brush) else {
        return;
    };
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else {
            return;
        };
        let Ok(sink) = geom.Open() else {
            return;
        };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, &br, None);
    }
}

/// Draws a 3-stop horizontal gradient hairline (`transparent -> color_mid -> transparent`)
/// optionally crowned with a centered filled diamond (`diamond_r > 0.0`).
#[allow(clippy::too_many_arguments)]
pub fn draw_star_divider(
    factory: &ID2D1Factory,
    rt: &ID2D1RenderTarget,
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
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: transparent,
        },
        D2D1_GRADIENT_STOP {
            position: 0.5,
            color: color_mid,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: transparent,
        },
    ];
    unsafe {
        if let Ok(col) =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        {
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
        fill_diamond(
            factory,
            rt,
            (x0 + x1) * 0.5,
            y,
            diamond_r,
            diamond_r,
            diamond_brush,
        );
    }
}
