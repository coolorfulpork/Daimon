// SPDX-License-Identifier: Apache-2.0
//! Crisp 24x24 vector rail icons ported from PanelUI (`icons.cpp`) onto Direct2D
//! with rounded caps and joins.

use crate::panel_theme::with_alpha;
use std::f32::consts::PI;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconId {
    Overview,
    Input,
    Look,
    Motion,
    Lexicon,
    Ai,
    Keys,
    Sun,
    Moon,
    ArrowsHorizontal,
    ArrowsVertical,
}

struct IconSpace {
    c: (f32, f32),
    s: f32,
    thick: f32,
}

impl IconSpace {
    fn p(&self, x: f32, y: f32) -> D2D_POINT_2F {
        D2D_POINT_2F {
            x: self.c.0 + (x - 12.0) * self.s,
            y: self.c.1 + (y - 12.0) * self.s,
        }
    }
}

fn stroke_poly(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    style: Option<&ID2D1StrokeStyle>,
    sp: &IconSpace,
    pts_xy: &[(f32, f32)],
    brush: &ID2D1SolidColorBrush,
    closed: bool,
) {
    if pts_xy.len() < 2 {
        return;
    }
    let pts: Vec<D2D_POINT_2F> = pts_xy.iter().map(|&(x, y)| sp.p(x, y)).collect();
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else {
            return;
        };
        let Ok(sink) = geom.Open() else {
            return;
        };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        let _ = sink.Close();
        ctx.DrawGeometry(&geom, brush, sp.thick, style);
    }
}

fn stroke_arc(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    style: Option<&ID2D1StrokeStyle>,
    sp: &IconSpace,
    cx: f32,
    cy: f32,
    r: f32,
    a0: f32,
    a1: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let mut pts = Vec::with_capacity(16);
    for i in 0..16 {
        let t = i as f32 / 15.0;
        let a = a0 + (a1 - a0) * t;
        pts.push((cx + a.cos() * r, cy + a.sin() * r));
    }
    stroke_poly(factory, ctx, style, sp, &pts, brush, false);
}

pub fn draw_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    style: Option<&ID2D1StrokeStyle>,
    id: IconId,
    center: (f32, f32),
    size: f32,
    col: D2D1_COLOR_F,
) {
    let Ok(brush) = (unsafe { ctx.CreateSolidColorBrush(&col, None) }) else {
        return;
    };
    let s = size / 24.0;
    let sp = IconSpace {
        c: center,
        s,
        thick: (1.6 * s).max(1.0),
    };

    unsafe {
        match id {
            IconId::Overview => {
                stroke_arc(factory, ctx, style, &sp, 18.6, 19.0, 1.4, 0.0, PI * 0.5, &brush);
                stroke_arc(factory, ctx, style, &sp, 5.4, 19.0, 1.4, PI * 0.5, PI, &brush);
                stroke_poly(factory, ctx, style, &sp, &[(4.0, 10.6), (12.0, 4.0), (20.0, 10.6)], &brush, false);
                stroke_poly(factory, ctx, style, &sp, &[(20.0, 10.6), (20.0, 19.0), (18.6, 20.4)], &brush, false);
                stroke_poly(
                    factory,
                    ctx,
                    style,
                    &sp,
                    &[
                        (18.6, 20.4),
                        (15.2, 20.4),
                        (15.2, 15.2),
                        (8.8, 15.2),
                        (8.8, 20.4),
                        (5.4, 20.4),
                    ],
                    &brush,
                    false,
                );
                stroke_poly(factory, ctx, style, &sp, &[(5.4, 20.4), (4.0, 19.0), (4.0, 10.6)], &brush, false);
            }
            IconId::Input => {
                let r = 1.6 * sp.s;
                for (cx, cy) in [(4.0, 4.0), (13.0, 4.0), (4.0, 13.0), (13.0, 13.0)] {
                    let a = sp.p(cx, cy);
                    let b = sp.p(cx + 7.0, cy + 7.0);
                    ctx.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: a.x,
                                top: a.y,
                                right: b.x,
                                bottom: b.y,
                            },
                            radiusX: r,
                            radiusY: r,
                        },
                        &brush,
                        sp.thick,
                        style,
                    );
                }
            }
            IconId::Look => {
                let c = sp.p(12.0, 12.0);
                let rad = 7.6 * sp.s;
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: c,
                        radiusX: rad,
                        radiusY: rad,
                    },
                    &brush,
                    sp.thick,
                    style,
                );
                if let (Ok(geom), Ok(half_br)) = (
                    factory.CreatePathGeometry(),
                    ctx.CreateSolidColorBrush(&with_alpha(col, col.a * 0.55), None),
                ) {
                    if let Ok(sink) = geom.Open() {
                        sink.BeginFigure(D2D_POINT_2F { x: c.x, y: c.y - rad }, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: D2D_POINT_2F { x: c.x, y: c.y + rad },
                            size: D2D_SIZE_F {
                                width: rad,
                                height: rad,
                            },
                            rotationAngle: 0.0,
                            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                            arcSize: D2D1_ARC_SIZE_SMALL,
                        });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        ctx.FillGeometry(&geom, &half_br, None);
                    }
                }
            }
            IconId::Motion => {
                stroke_poly(
                    factory,
                    ctx,
                    style,
                    &sp,
                    &[
                        (13.4, 3.2),
                        (5.8, 13.4),
                        (11.1, 13.4),
                        (10.0, 20.8),
                        (18.0, 10.2),
                        (12.6, 10.2),
                    ],
                    &brush,
                    true,
                );
            }
            IconId::Lexicon => {
                for bar in [
                    [(4.0, 19.0), (4.0, 9.0)],
                    [(9.3, 19.0), (9.3, 5.0)],
                    [(14.7, 19.0), (14.7, 12.0)],
                    [(20.0, 19.0), (20.0, 15.0)],
                ] {
                    ctx.DrawLine(sp.p(bar[0].0, bar[0].1), sp.p(bar[1].0, bar[1].1), &brush, sp.thick, style);
                }
            }
            IconId::Ai => {
                let c = sp.p(12.0, 12.0);
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: c,
                        radiusX: 7.4 * sp.s,
                        radiusY: 7.4 * sp.s,
                    },
                    &brush,
                    sp.thick,
                    style,
                );
                let star = [
                    sp.p(12.0, 7.6),
                    sp.p(13.1, 10.9),
                    sp.p(16.4, 12.0),
                    sp.p(13.1, 13.1),
                    sp.p(12.0, 16.4),
                    sp.p(10.9, 13.1),
                    sp.p(7.6, 12.0),
                    sp.p(10.9, 10.9),
                ];
                if let Ok(geom) = factory.CreatePathGeometry() {
                    if let Ok(sink) = geom.Open() {
                        sink.BeginFigure(star[0], D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(&star[1..]);
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        ctx.FillGeometry(&geom, &brush, None);
                    }
                }
            }
            IconId::Keys => {
                let a = sp.p(3.0, 6.0);
                let b = sp.p(21.0, 18.0);
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: a.x,
                            top: a.y,
                            right: b.x,
                            bottom: b.y,
                        },
                        radiusX: 2.6 * sp.s,
                        radiusY: 2.6 * sp.s,
                    },
                    &brush,
                    sp.thick,
                    style,
                );
                for x in [6.5_f32, 9.5, 12.5, 15.5] {
                    ctx.DrawLine(sp.p(x, 10.0), sp.p(x + 1.0, 10.0), &brush, sp.thick, style);
                }
                ctx.DrawLine(sp.p(8.0, 14.0), sp.p(16.0, 14.0), &brush, sp.thick, style);
            }
            IconId::ArrowsHorizontal | IconId::ArrowsVertical => {
                let pt = |along: f32, across: f32| {
                    if id == IconId::ArrowsHorizontal {
                        sp.p(along, across)
                    } else {
                        sp.p(across, along)
                    }
                };
                ctx.DrawLine(pt(3.0, 12.0), pt(21.0, 12.0), &brush, sp.thick, style);
                let p_left = if id == IconId::ArrowsHorizontal {
                    vec![(8.0, 7.0), (3.0, 12.0), (8.0, 17.0)]
                } else {
                    vec![(7.0, 8.0), (12.0, 3.0), (17.0, 8.0)]
                };
                let p_right = if id == IconId::ArrowsHorizontal {
                    vec![(16.0, 7.0), (21.0, 12.0), (16.0, 17.0)]
                } else {
                    vec![(7.0, 16.0), (12.0, 21.0), (17.0, 16.0)]
                };
                stroke_poly(factory, ctx, style, &sp, &p_left, &brush, false);
                stroke_poly(factory, ctx, style, &sp, &p_right, &brush, false);
            }
            IconId::Sun => {
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: sp.c.0, y: sp.c.1 },
                        radiusX: 4.3 * sp.s,
                        radiusY: 4.3 * sp.s,
                    },
                    &brush,
                    sp.thick,
                    style,
                );
                for i in 0..8 {
                    let a = i as f32 * PI * 0.25;
                    let (sa, ca) = a.sin_cos();
                    ctx.DrawLine(
                        sp.p(12.0 + 7.4 * ca, 12.0 + 7.4 * sa),
                        sp.p(12.0 + 10.0 * ca, 12.0 + 10.0 * sa),
                        &brush,
                        sp.thick,
                        style,
                    );
                }
            }
            IconId::Moon => {
                if let Ok(geom) = factory.CreatePathGeometry() {
                    if let Ok(sink) = geom.Open() {
                        let tip = sp.p(10.4, 3.5);
                        sink.BeginFigure(tip, D2D1_FIGURE_BEGIN_HOLLOW);
                        for (c1, c2, e) in [
                            ((8.0, 7.0), (8.6, 11.8), (11.9, 14.4)),
                            ((14.4, 16.4), (18.0, 16.7), (20.7, 15.3)),
                            ((19.3, 19.7), (14.7, 22.2), (10.1, 21.0)),
                            ((5.3, 19.8), (2.3, 15.0), (3.6, 10.2)),
                            ((4.4, 6.9), (6.9, 4.4), (10.4, 3.5)),
                        ] {
                            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                point1: sp.p(c1.0, c1.1),
                                point2: sp.p(c2.0, c2.1),
                                point3: sp.p(e.0, e.1),
                            });
                        }
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        ctx.DrawGeometry(&geom, &brush, sp.thick, style);
                    }
                }
            }
        }
    }
}
