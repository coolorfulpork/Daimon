// SPDX-License-Identifier: Apache-2.0
//! Reserved software upgrade dialog faithfully recreated from Leibox
//! `glass-badge-upgrade` in pure Rust + Direct2D 1.1 (zero WebGL/WebView2,
//! zero network DLLs).
//!
//! Reads optional `<data_dir>/update_notice.ini` so future release pipelines
//! can surface updates without adding network imports to `daimon-settings`.

use crate::panel_math::{cubic_bezier, saturate, RectF};
use crate::panel_theme::{fade, lerp_color, PanelTheme};
use crate::panel_widgets::{
    draw_text_centered, fill_round_rect, fill_round_rect_vgrad, soft_blob, stroke_round_rect,
};
use crate::settings_store::atomic_write;
use std::f32::consts::TAU;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::OnceLock;
use windows::core::Interface;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1RenderTarget,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteTextFormat};

const NOTICE_FILE: &str = "update_notice.ini";
const DEFAULT_RELEASES_URL: &str = "https://github.com/coolorfulpork/Daimon/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateNotice {
    pub version: String,
    pub title_zh: String,
    pub title_en: String,
    pub notes_zh: String,
    pub notes_en: String,
    pub download_url: String,
    pub dismissed: bool,
    pub from_file: bool,
}

impl UpdateNotice {
    pub fn load_pending(data_dir: &Path) -> Option<Self> {
        let raw = std::fs::read_to_string(data_dir.join(NOTICE_FILE)).ok()?;
        let parsed = Self::parse_ini(&raw)?;
        if parsed.dismissed
            || parsed.version.is_empty()
            || parsed.version.trim_start_matches('v') == env!("CARGO_PKG_VERSION")
        {
            return None;
        }
        Some(parsed)
    }

    pub fn parse_ini(raw: &str) -> Option<Self> {
        let mut n = Self {
            version: String::new(),
            title_zh: String::new(),
            title_en: String::new(),
            notes_zh: String::new(),
            notes_en: String::new(),
            download_url: DEFAULT_RELEASES_URL.to_owned(),
            dismissed: false,
            from_file: true,
        };
        for line in raw.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let Some((k, v)) = t.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "version" => n.version = v.to_owned(),
                "title_zh" => n.title_zh = v.to_owned(),
                "title_en" => n.title_en = v.to_owned(),
                "notes_zh" => n.notes_zh = v.replace("\\n", "\n"),
                "notes_en" => n.notes_en = v.replace("\\n", "\n"),
                "download_url" => {
                    if v.starts_with("https://") {
                        n.download_url = v.to_owned();
                    }
                }
                "dismissed" => n.dismissed = matches!(v, "1" | "true" | "TRUE"),
                _ => {}
            }
        }
        if n.version.is_empty() {
            None
        } else {
            Some(n)
        }
    }

    pub fn reserved_preview() -> Self {
        let cur = env!("CARGO_PKG_VERSION");
        Self {
            version: format!("v{cur}"),
            title_zh: "Daimon 版本升级通道".to_owned(),
            title_en: "Daimon Update Channel".to_owned(),
            notes_zh: format!("当前已是最新版本 v{cur}。\n新版本发布后将在此处提示并引导升级。"),
            notes_en: format!("You are up to date on v{cur}.\nFuture releases will appear right here."),
            download_url: DEFAULT_RELEASES_URL.to_owned(),
            dismissed: false,
            from_file: false,
        }
    }

    pub fn dismiss(&mut self, data_dir: &Path) {
        self.dismissed = true;
        if !self.from_file {
            return;
        }
        let content = format!(
            "version={}\ntitle_zh={}\ntitle_en={}\nnotes_zh={}\nnotes_en={}\ndownload_url={}\ndismissed=true\n",
            self.version,
            self.title_zh,
            self.title_en,
            self.notes_zh.replace('\n', "\\n"),
            self.notes_en.replace('\n', "\\n"),
            self.download_url,
        );
        let _ = atomic_write(&data_dir.join(NOTICE_FILE), content.as_bytes());
    }

    pub fn title(&self, en: bool) -> &str {
        if en {
            if self.title_en.is_empty() { "Daimon Update Channel" } else { &self.title_en }
        } else if self.title_zh.is_empty() {
            "Daimon 版本升级通道"
        } else {
            &self.title_zh
        }
    }

    pub fn notes(&self, en: bool) -> &str {
        if en { &self.notes_en } else { &self.notes_zh }
    }
}

/// Exact Leibox rounded-square smooth-min union SDF (`b=0.72, r=0.178, k=0.128`).
fn sd_rounded_box(px: f32, py: f32, b: f32, r: f32) -> f32 {
    let qx = px.abs() - (b - r);
    let qy = py.abs() - (b - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn scallop_sdf(x: f32, y: f32) -> f32 {
    const B: f32 = 0.72;
    const R: f32 = 0.178;
    const K: f32 = 0.128;
    let d1 = sd_rounded_box(x, y, B, R);
    let c = std::f32::consts::FRAC_1_SQRT_2;
    let rx = x * c - y * c;
    let ry = x * c + y * c;
    let d2 = sd_rounded_box(rx, ry, B, R);
    let h = (K - (d1 - d2).abs()).max(0.0);
    d1.min(d2) - (h * h) / (4.0 * K)
}

/// 128-angle 20-step bisection contour of the scalloped 8-point starburst badge.
pub fn scallop_unit_polygon() -> &'static [(f32, f32)] {
    static CONTOUR: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    CONTOUR.get_or_init(|| {
        const N: usize = 128;
        let mut pts = Vec::with_capacity(N);
        for i in 0..N {
            let theta = (i as f32 / N as f32) * TAU;
            let (sin_t, cos_t) = theta.sin_cos();
            let mut lo = 0.15_f32;
            let mut hi = 1.45_f32;
            for _ in 0..20 {
                let mid = (lo + hi) * 0.5;
                if scallop_sdf(cos_t * mid, sin_t * mid) < 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let rad = (lo + hi) * 0.5;
            pts.push((cos_t * rad, sin_t * rad));
        }
        pts
    })
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SpringKd {
    x: f32,
    v: f32,
    k: f32,
    d: f32,
}

impl SpringKd {
    fn new(init: f32, k: f32, d: f32) -> Self {
        Self { x: init, v: 0.0, k, d }
    }

    fn step(&mut self, target: f32, sub_dt: f32) {
        let a = -self.k * (self.x - target);
        self.v += a * sub_dt;
        self.v *= (-self.d * sub_dt).exp();
        self.x += self.v * sub_dt;
    }
}

#[derive(Clone, Copy, Debug)]
struct BadgeBody {
    pos: (f32, f32),
    scale: f32,
    pop_delay: f32,
    spin_dur: f32,
    warm: bool,
    blur_sigma: f32,
    sc: SpringKd,
    rot_y: SpringKd,
    rot_x: SpringKd,
    bounce_y: SpringKd,
    sway_z: SpringKd,
    bounce_timer: f32,
    hover_pend: bool,
}

impl BadgeBody {
    fn new(pos: (f32, f32), scale: f32, pop_delay: f32, spin_dur: f32, warm: bool, blur_sigma: f32) -> Self {
        Self {
            pos,
            scale,
            pop_delay,
            spin_dur,
            warm,
            blur_sigma,
            sc: SpringKd::new(0.0, 165.0, 11.8),
            rot_y: SpringKd::new(TAU, 58.0, 10.8),
            rot_x: SpringKd::new(0.0, 56.0, 10.2),
            bounce_y: SpringKd::new(0.0, 92.0, 7.6),
            sway_z: SpringKd::new(0.0, 85.0, 7.2),
            bounce_timer: -1.0,
            hover_pend: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UpgradeHits {
    pub card: RectF,
    pub primary_btn: RectF,
    pub secondary_btn: RectF,
}

pub struct UpgradeModalState {
    pub open: bool,
    pub notice: UpdateNotice,
    pub elapsed: f32,
    pub card_anim: f32,
    pub primary_hover: bool,
    pub primary_pressed: bool,
    pub primary_glow_alpha: f32,
    pub primary_glow_x: SpringKd,
    pub pink_mix: f32,
    pub last_flip_t: f32,
    pub hits: UpgradeHits,
    badges: [BadgeBody; 5],
}

impl UpgradeModalState {
    pub fn new(notice: UpdateNotice) -> Self {
        Self {
            open: false,
            notice,
            elapsed: 0.0,
            card_anim: 0.0,
            primary_hover: false,
            primary_pressed: false,
            primary_glow_alpha: 0.0,
            primary_glow_x: SpringKd::new(0.5, 110.0, 18.0),
            pink_mix: 0.0,
            last_flip_t: -10.0,
            hits: UpgradeHits::default(),
            badges: [
                // 0: Hero center (sharp)
                BadgeBody::new((0.0, 0.15), 1.30, 0.05, 0.86, false, 0.0),
                // 1: Top-left (slight DOF blur)
                BadgeBody::new((-3.02, 0.98), 0.63, 0.12, 1.02, false, 2.2),
                // 2: Top-right (warm violet-peach, medium DOF blur)
                BadgeBody::new((1.94, 1.46), 0.48, 0.17, 0.98, true, 4.4),
                // 3: Bottom-left (medium DOF blur)
                BadgeBody::new((-2.10, -1.14), 0.43, 0.22, 0.94, false, 4.8),
                // 4: Right foreground close-up (clipped & heavy bokeh blur)
                BadgeBody::new((3.60, 0.20), 1.18, 0.10, 1.08, true, 9.0),
            ],
        }
    }

    pub fn open_with(&mut self, notice: UpdateNotice) {
        *self = Self::new(notice);
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.primary_hover = false;
        self.primary_pressed = false;
    }

    pub fn is_visible(&self) -> bool {
        self.open || self.card_anim > 0.01
    }

    pub fn update_hover(&mut self, mouse: (f32, f32)) {
        if !self.open {
            self.primary_hover = false;
            return;
        }
        let now_hov = self.hits.primary_btn.contains(mouse.0, mouse.1);
        if now_hov && !self.primary_hover && (self.elapsed - self.last_flip_t) >= 0.52 {
            self.trigger_flip();
        }
        self.primary_hover = now_hov;
    }

    pub fn trigger_flip(&mut self) {
        self.last_flip_t = self.elapsed;
        // Reverse 360-degree X-flip + upward bounce pulse on hero badge
        self.badges[0].rot_x.x = -TAU;
        self.badges[0].rot_x.v = 1.6;
        self.badges[0].bounce_y.v += 2.8;
        self.badges[0].sway_z.v += 1.4;
        // Staggered satellite mini-bounces (55 / 95 / 75 / 120 ms)
        const DELAYS: [f32; 4] = [0.055, 0.095, 0.075, 0.120];
        for (i, &d) in DELAYS.iter().enumerate() {
            self.badges[i + 1].bounce_timer = d;
            self.badges[i + 1].hover_pend = true;
        }
    }

    pub fn step(&mut self, dt_raw: f32, mouse: (f32, f32), animate: bool) {
        let dt = dt_raw.clamp(0.0, 0.05);
        if !animate {
            self.card_anim = if self.open { 1.0 } else { 0.0 };
            for b in &mut self.badges {
                b.sc.x = 1.0;
                b.sc.v = 0.0;
                b.rot_y.x = 0.0;
                b.rot_y.v = 0.0;
                b.rot_x.x = 0.0;
                b.rot_x.v = 0.0;
                b.bounce_y.x = 0.0;
                b.sway_z.x = 0.0;
            }
            return;
        }

        if self.open {
            self.elapsed += dt;
            let k_open = 1.0 - (-dt * 12.0).exp();
            self.card_anim = (self.card_anim + (1.0 - self.card_anim) * k_open).clamp(0.0, 1.0);
        } else {
            let k_close = 1.0 - (-dt * 14.0).exp();
            self.card_anim = (self.card_anim - self.card_anim * k_close).max(0.0);
        }

        // Primary button cursor aurora fade & horizontal spring
        let glow_target = if self.primary_hover { 1.0 } else { 0.0 };
        let glow_rate = if self.primary_hover { 7.5 } else { 4.2 };
        self.primary_glow_alpha += (glow_target - self.primary_glow_alpha) * (1.0 - (-glow_rate * dt).exp());
        self.pink_mix += (glow_target - self.pink_mix) * (1.0 - (-6.0 * dt).exp());

        let gx_target = if self.hits.primary_btn.w > 1.0 && self.primary_hover {
            saturate((mouse.0 - self.hits.primary_btn.x) / self.hits.primary_btn.w)
        } else {
            0.5
        };

        // Sub-stepped integration (<= 1/120 s)
        let steps = ((dt / (1.0 / 120.0)).ceil() as usize).clamp(1, 8);
        let sub_dt = dt / steps as f32;
        for _ in 0..steps {
            self.primary_glow_x.step(gx_target, sub_dt);
            for (idx, b) in self.badges.iter_mut().enumerate() {
                if self.elapsed >= b.pop_delay {
                    b.sc.step(1.0, sub_dt);
                    let spin_t = ((self.elapsed - b.pop_delay) / b.spin_dur).clamp(0.0, 1.0);
                    let _ = spin_t;
                    b.rot_y.step(0.0, sub_dt);
                }
                if b.hover_pend {
                    b.bounce_timer -= sub_dt;
                    if b.bounce_timer <= 0.0 {
                        b.hover_pend = false;
                        b.bounce_y.v += 1.6 + (idx % 2) as f32 * 0.4;
                        b.sway_z.v += if idx % 2 == 0 { 0.9 } else { -0.9 };
                    }
                }
                b.rot_x.step(0.0, sub_dt);
                b.bounce_y.step(0.0, sub_dt);
                b.sway_z.step(0.0, sub_dt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        dwrite: &IDWriteFactory,
        fmt_title: &IDWriteTextFormat,
        fmt_body: &IDWriteTextFormat,
        fmt_btn: &IDWriteTextFormat,
        p_rect: RectF,
        panel_radius: f32,
        s: f32,
        ga: f32,
        th: &PanelTheme,
        en: bool,
        mouse: (f32, f32),
    ) {
        if !self.is_visible() {
            return;
        }
        let ma = cubic_bezier(0.22, 1.0, 0.36, 1.0, saturate(self.card_anim)) * ga;
        if ma <= 0.005 {
            return;
        }
        let light = !th.night;

        // Backdrop scrim
        fill_round_rect(
            ctx,
            p_rect,
            panel_radius,
            D2D1_COLOR_F {
                r: if light { 0.08 } else { 0.01 },
                g: if light { 0.09 } else { 0.01 },
                b: if light { 0.14 } else { 0.03 },
                a: (if light { 0.36 } else { 0.62 }) * ma,
            },
        );

        let scale = 0.955 + 0.045 * ma;
        let cw = 416.0 * s * scale;
        let ch = 446.0 * s * scale;
        let slide_y = (1.0 - ma) * 8.0 * s;
        let card = RectF::new(
            p_rect.x + (p_rect.w - cw) * 0.5,
            p_rect.y + (p_rect.h - ch) * 0.5 + slide_y,
            cw,
            ch,
        );
        let cr = 26.0 * s;
        self.hits.card = card;

        // Ambient floating card shadow
        soft_blob(
            ctx,
            (card.x + card.w * 0.5, card.y + card.h * 0.5 + 16.0 * s),
            card.w * 0.54,
            D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: (if light { 0.16 } else { 0.54 }) * ma },
            14,
        );

        // Clip entire modal inside rounded 26px card
        let rt: &ID2D1RenderTarget = ctx;
        unsafe {
            let Ok(clip_g) = factory.CreateRoundedRectangleGeometry(&card.rounded(cr)) else {
                return;
            };
            let Ok(layer) = ctx.CreateLayer(None) else {
                return;
            };
            let mut lp = D2D1_LAYER_PARAMETERS {
                contentBounds: card.to_d2d(),
                geometricMask: ManuallyDrop::new(clip_g.cast::<ID2D1Geometry>().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);

            // Card base fill
            let (card_bg_t, card_bg_b) = if light {
                (
                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.99 * ma },
                    D2D1_COLOR_F { r: 0.985, g: 0.985, b: 0.99, a: 0.99 * ma },
                )
            } else {
                (
                    D2D1_COLOR_F { r: 0.07, g: 0.055, b: 0.09, a: 0.97 * ma },
                    D2D1_COLOR_F { r: 0.035, g: 0.025, b: 0.045, a: 0.99 * ma },
                )
            };
            fill_round_rect_vgrad(ctx, card, cr, card_bg_t, card_bg_b);

            // Upper 228px Hero Sky Stage
            let stage_h = 228.0 * s * scale;
            let stage = RectF::new(card.x, card.y, card.w, stage_h);
            if light {
                let sky_stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.580, g: 0.788, b: 1.000, a: ma } }, // #94C9FF
                    D2D1_GRADIENT_STOP { position: 0.35, color: D2D1_COLOR_F { r: 0.812, g: 0.910, b: 1.000, a: ma } }, // #CFE8FF
                    D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 0.945, g: 0.972, b: 1.000, a: ma } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.000, g: 1.000, b: 1.000, a: ma } },
                ];
                if let Ok(col) = rt.CreateGradientStopCollection(&sky_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: stage.x + stage.w * 0.15, y: stage.y },
                        endPoint: D2D_POINT_2F { x: stage.x + stage.w * 0.5, y: stage.y + stage.h },
                    };
                    if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                        ctx.FillRectangle(&stage.to_d2d(), &br);
                    }
                }
            } else {
                let sky_stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.106, g: 0.208, b: 0.361, a: ma } }, // #1B355C
                    D2D1_GRADIENT_STOP { position: 0.42, color: D2D1_COLOR_F { r: 0.169, g: 0.141, b: 0.267, a: ma } }, // #2B2444
                    D2D1_GRADIENT_STOP { position: 0.84, color: D2D1_COLOR_F { r: 0.09, g: 0.06, b: 0.11, a: ma } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.06, g: 0.045, b: 0.075, a: ma } },
                ];
                if let Ok(col) = rt.CreateGradientStopCollection(&sky_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: stage.x, y: stage.y },
                        endPoint: D2D_POINT_2F { x: stage.x + stage.w * 0.4, y: stage.y + stage.h },
                    };
                    if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                        ctx.FillRectangle(&stage.to_d2d(), &br);
                    }
                }
            }

            // 5 Floating 3D Pearlescent Badges (back -> hero -> right bokeh foreground)
            let sc_unit = 44.0 * s * scale;
            let st_cx = stage.x + stage.w * 0.50;
            let st_cy = stage.y + stage.h * 0.52;
            let order = [3usize, 2, 1, 0, 4];
            for idx in order {
                let b = &self.badges[idx];
                let pop = b.sc.x.clamp(0.0, 1.25);
                if pop <= 0.02 {
                    continue;
                }
                let bob = (self.elapsed * 1.45 + idx as f32 * 1.3).sin() * if idx == 0 { 4.5 } else { 2.8 } * s;
                let bx = st_cx + b.pos.0 * sc_unit;
                let by = st_cy - b.pos.1 * sc_unit - b.bounce_y.x * 16.0 * s + bob;
                let radius = 48.0 * s * scale * b.scale * pop;
                let cos_y = b.rot_y.x.cos().abs().max(0.24);
                let cos_x = b.rot_x.x.cos().abs().max(0.24);
                let angle_z = b.sway_z.x * 0.14 + (self.elapsed * 0.9 + idx as f32).sin() * 0.04;

                if idx == 0 {
                    // Breathing elliptical blue shadow beneath hero badge
                    let sh_k = (1.0 - (b.bounce_y.x * 0.28).clamp(0.0, 0.55)).clamp(0.45, 1.0);
                    soft_blob(
                        ctx,
                        (bx, stage.y + stage.h * 0.87),
                        radius * 0.72 * sh_k,
                        D2D1_COLOR_F {
                            r: if light { 0.28 } else { 0.36 },
                            g: if light { 0.50 } else { 0.52 },
                            b: 0.94,
                            a: (if light { 0.28 } else { 0.34 }) * sh_k * ma,
                        },
                        10,
                    );
                }

                draw_pearlescent_badge(
                    factory,
                    ctx,
                    bx,
                    by,
                    radius,
                    cos_y,
                    cos_x,
                    angle_z,
                    b.warm,
                    if idx == 0 { self.pink_mix } else { 0.0 },
                    b.blur_sigma * s,
                    ma,
                );
            }

            // Bottom 18% soft mist fade into card body
            let mist_h = stage.h * 0.24;
            let mist_r = D2D_RECT_F {
                left: stage.x,
                top: stage.y + stage.h - mist_h,
                right: stage.x + stage.w,
                bottom: stage.y + stage.h + 2.0,
            };
            let mist_col = if light {
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: ma }
            } else {
                D2D1_COLOR_F { r: 0.06, g: 0.045, b: 0.075, a: ma }
            };
            if let Some(mg) = crate::panel_widgets::make_vgrad(
                ctx,
                mist_r.top,
                mist_r.bottom,
                fade(mist_col, 0.0),
                mist_col,
            ) {
                ctx.FillRectangle(&mist_r, &mg);
            }

            // Typography (Title + 2-line description)
            let body_y = stage.y + stage.h + 4.0 * s;
            let title_col = if light {
                D2D1_COLOR_F { r: 0.075, g: 0.075, b: 0.085, a: ma }
            } else {
                D2D1_COLOR_F { r: 0.97, g: 0.95, b: 0.98, a: ma }
            };
            let sub_col = if light {
                D2D1_COLOR_F { r: 0.376, g: 0.376, b: 0.392, a: ma } // #606060
            } else {
                D2D1_COLOR_F { r: 0.72, g: 0.69, b: 0.76, a: ma }
            };
            draw_text_centered(
                ctx,
                dwrite,
                fmt_title,
                self.notice.title(en),
                RectF::new(card.x + 24.0 * s, body_y, card.w - 48.0 * s, 28.0 * s),
                title_col,
            );
            draw_text_centered(
                ctx,
                dwrite,
                fmt_body,
                self.notice.notes(en),
                RectF::new(card.x + 28.0 * s, body_y + 34.0 * s, card.w - 56.0 * s, 46.0 * s),
                sub_col,
            );

            // Stacked Primary + Secondary Action Buttons (height=40*s, radius=10*s)
            let btn_w = card.w - 52.0 * s;
            let btn_h = 40.0 * s * scale;
            let btn_x = card.x + 26.0 * s;
            let pri_y = card.y + card.h - 30.0 * s - btn_h * 2.0 - 8.0 * s;
            let sec_y = pri_y + btn_h + 8.0 * s;

            let pri_base = RectF::new(btn_x, pri_y, btn_w, btn_h);
            let sec_r = RectF::new(btn_x, sec_y, btn_w, btn_h);
            self.hits.primary_btn = pri_base;
            self.hits.secondary_btn = sec_r;

            let p_scale = if self.primary_pressed { 0.986 } else { 1.0 };
            let pw = pri_base.w * p_scale;
            let ph = pri_base.h * p_scale;
            let pri_r = RectF::new(
                pri_base.x + (pri_base.w - pw) * 0.5,
                pri_base.y + (pri_base.h - ph) * 0.5,
                pw,
                ph,
            );

            // Primary Obsidian Button (`#131313`) with cursor-tracking aurora sweep
            let btn_rad = 10.0 * s;
            fill_round_rect(
                ctx,
                pri_r,
                btn_rad,
                D2D1_COLOR_F { r: 0.075, g: 0.075, b: 0.082, a: ma }, // #131313
            );
            if self.primary_glow_alpha > 0.01 {
                let gx = pri_r.x + pri_r.w * self.primary_glow_x.x.clamp(0.0, 1.0);
                let gy = pri_r.y + pri_r.h * 0.5;
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.878, g: 0.400, b: 0.722, a: 0.82 * self.primary_glow_alpha * ma } },
                    D2D1_GRADIENT_STOP { position: 0.36, color: D2D1_COLOR_F { r: 0.310, g: 0.275, b: 0.898, a: 0.76 * self.primary_glow_alpha * ma } },
                    D2D1_GRADIENT_STOP { position: 0.68, color: D2D1_COLOR_F { r: 0.086, g: 0.282, b: 0.659, a: 0.68 * self.primary_glow_alpha * ma } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.02, g: 0.03, b: 0.08, a: 0.0 } },
                ];
                if let (Ok(bg_clip), Ok(blayer), Ok(col)) = (
                    factory.CreateRoundedRectangleGeometry(&pri_r.rounded(btn_rad)),
                    ctx.CreateLayer(None),
                    rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP),
                ) {
                    let mut blp = D2D1_LAYER_PARAMETERS {
                        contentBounds: pri_r.to_d2d(),
                        geometricMask: ManuallyDrop::new(bg_clip.cast::<ID2D1Geometry>().ok()),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: Matrix3x2::identity(),
                        opacity: 1.0,
                        opacityBrush: ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    };
                    ID2D1RenderTarget::PushLayer(ctx, &blp, &blayer);
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: D2D_POINT_2F { x: gx, y: gy },
                        gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        radiusX: pri_r.w * 0.58,
                        radiusY: pri_r.h * 1.45,
                    };
                    if let Ok(br) = ctx.CreateRadialGradientBrush(&props, None, &col) {
                        ctx.FillRectangle(&pri_r.to_d2d(), &br);
                    }
                    ctx.PopLayer();
                    ManuallyDrop::drop(&mut blp.geometricMask);
                    ManuallyDrop::drop(&mut blp.opacityBrush);
                }
            }
            stroke_round_rect(
                ctx,
                pri_r,
                btn_rad,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: (if light { 0.14 } else { 0.24 } + 0.24 * self.primary_glow_alpha) * ma,
                },
                1.0,
            );
            let pri_lbl = if self.notice.from_file {
                if en { "Upgrade now" } else { "立即升级" }
            } else if en {
                "View Releases"
            } else {
                "查看发行版"
            };
            draw_text_centered(
                ctx,
                dwrite,
                fmt_btn,
                pri_lbl,
                pri_r,
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: ma },
            );

            // Secondary Button (`Not now` / `暂时不用`)
            let sec_hov = sec_r.contains(mouse.0, mouse.1);
            let sec_bg = if light {
                D2D1_COLOR_F {
                    r: if sec_hov { 0.96 } else { 1.0 },
                    g: if sec_hov { 0.965 } else { 1.0 },
                    b: if sec_hov { 0.98 } else { 1.0 },
                    a: ma,
                }
            } else {
                D2D1_COLOR_F {
                    r: if sec_hov { 0.16 } else { 0.11 },
                    g: if sec_hov { 0.14 } else { 0.095 },
                    b: if sec_hov { 0.20 } else { 0.14 },
                    a: ma,
                }
            };
            let sec_border = if light {
                D2D1_COLOR_F { r: 0.882, g: 0.882, b: 0.882, a: ma } // #E1E1E1
            } else {
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 * ma }
            };
            fill_round_rect(ctx, sec_r, btn_rad, sec_bg);
            stroke_round_rect(ctx, sec_r, btn_rad, sec_border, 1.0);
            draw_text_centered(
                ctx,
                dwrite,
                fmt_btn,
                if en { "Not now" } else { "暂时不用" },
                sec_r,
                title_col,
            );

            ctx.PopLayer();
            ManuallyDrop::drop(&mut lp.geometricMask);
            ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        // Crisp 1px outer card rim
        stroke_round_rect(
            ctx,
            card,
            cr,
            if light {
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.08 * ma }
            } else {
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.18 * ma }
            },
            1.0,
        );
    }
}

/// Renders one scalloped 3D pearlescent glass badge with simulated extruded depth
/// bevel, Fresnel glass rim, diagonal blue-to-pink pearl shading, soft bokeh
/// layering for DOF satellites, and beveled cobalt-indigo checkmark.
#[allow(clippy::too_many_arguments)]
fn draw_pearlescent_badge(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    cos_y: f32,
    cos_x: f32,
    angle_z: f32,
    warm: bool,
    pink_mix: f32,
    blur_sigma: f32,
    ga: f32,
) {
    let unit = scallop_unit_polygon();
    let rt: &ID2D1RenderTarget = ctx;
    let (sz, cz) = angle_z.sin_cos();

    let build_geom = |scale: f32, ox: f32, oy: f32| {
        let g = unsafe { factory.CreatePathGeometry().ok()? };
        let sink = unsafe { g.Open().ok()? };
        let map_pt = |(ux, uy): (f32, f32)| {
            let x = ux * scale * cos_y;
            let y = uy * scale * cos_x;
            D2D_POINT_2F {
                x: cx + ox + x * cz - y * sz,
                y: cy + oy + x * sz + y * cz,
            }
        };
        unsafe {
            sink.BeginFigure(map_pt(unit[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &p in &unit[1..] {
                sink.AddLine(map_pt(p));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
        }
        Some(g)
    };

    // Multi-ring premultiplied bokeh softness for DOF-blurred satellite badges
    if blur_sigma > 0.5 {
        let passes = ((blur_sigma * 0.85).ceil() as usize).clamp(3, 7);
        let alpha_base = (0.36 / passes as f32 * 2.15).clamp(0.06, 0.24) * ga;
        let (c0, c1) = if warm {
            (
                D2D1_COLOR_F { r: 0.56, g: 0.44, b: 0.90, a: alpha_base },
                D2D1_COLOR_F { r: 1.00, g: 0.66, b: 0.58, a: alpha_base },
            )
        } else {
            (
                D2D1_COLOR_F { r: 0.36, g: 0.66, b: 0.96, a: alpha_base },
                D2D1_COLOR_F { r: 0.98, g: 0.64, b: 0.84, a: alpha_base },
            )
        };
        for i in (0..passes).rev() {
            let spread = 1.0 + (i as f32 / passes as f32) * (blur_sigma * 0.042);
            if let Some(geom) = build_geom(radius * spread, 0.0, 0.0) {
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
                    D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
                ];
                unsafe {
                    if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: cx - radius, y: cy - radius },
                            endPoint: D2D_POINT_2F { x: cx + radius, y: cy + radius },
                        };
                        if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                            ctx.FillGeometry(&geom, &br, None);
                        }
                    }
                }
            }
        }
        // Soft blurred checkmark silhouette in center
        let ck_alpha = (0.64 - blur_sigma * 0.032).clamp(0.22, 0.64) * ga;
        draw_badge_checkmark(
            factory,
            ctx,
            cx,
            cy,
            radius,
            cos_y,
            cos_x,
            angle_z,
            D2D1_COLOR_F { r: 0.14, g: 0.16, b: 0.36, a: ck_alpha },
            D2D1_COLOR_F { r: 0.28, g: 0.24, b: 0.56, a: ck_alpha },
            blur_sigma > 5.0,
        );
        return;
    }

    // Hero crisp 3D extruded pearlescent glass badge
    let depth_x = (1.0 - cos_y) * 9.0 + 1.5;
    let depth_y = 4.2 + (1.0 - cos_x) * 8.0;
    if let Some(extrude_g) = build_geom(radius * 1.01, depth_x * 0.45, depth_y * 0.58) {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.22, g: 0.50, b: 0.88, a: 0.90 * ga } },
            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.92, g: 0.44, b: 0.72, a: 0.92 * ga } },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: cx - radius, y: cy - radius },
                    endPoint: D2D_POINT_2F { x: cx + radius, y: cy + radius },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillGeometry(&extrude_g, &br, None);
                }
            }
        }
    }

    if let Some(face_g) = build_geom(radius, 0.0, 0.0) {
        let c_blue = lerp_color(
            D2D1_COLOR_F { r: 0.30, g: 0.64, b: 0.95, a: 0.98 * ga },
            D2D1_COLOR_F { r: 0.96, g: 0.52, b: 0.76, a: 0.98 * ga },
            pink_mix * 0.42,
        );
        let c_pearl = D2D1_COLOR_F { r: 0.82, g: 0.90, b: 0.99, a: 0.98 * ga };
        let c_pink = D2D1_COLOR_F { r: 1.00, g: 0.62, b: 0.80, a: 0.98 * ga };
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: c_blue },
            D2D1_GRADIENT_STOP { position: 0.48, color: c_pearl },
            D2D1_GRADIENT_STOP { position: 1.0, color: c_pink },
        ];
        unsafe {
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: cx - radius * 0.85, y: cy - radius * 0.82 },
                    endPoint: D2D_POINT_2F { x: cx + radius * 0.85, y: cy + radius * 0.82 },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillGeometry(&face_g, &br, None);
                }
            }
            // Glass rim Fresnel outer stroke
            if let Ok(rim) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.90 * ga }, None) {
                ctx.DrawGeometry(&face_g, &rim, 1.5, None);
            }
        }
    }

    // Inner glass bevel ring (0.91 scale)
    if let Some(ring_g) = build_geom(radius * 0.90, 0.0, 0.0) {
        unsafe {
            if let Ok(br) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.68 * ga }, None) {
                ctx.DrawGeometry(&ring_g, &br, 1.0, None);
            }
        }
    }

    // Diagonal softbox glass specular ellipse on upper-left face
    unsafe {
        if let Ok(spec) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 * ga }, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - radius * 0.22 * cos_y, y: cy - radius * 0.34 * cos_x },
                    radiusX: radius * 0.44 * cos_y,
                    radiusY: radius * 0.20 * cos_x,
                },
                &spec,
            );
        }
    }

    // Central beveled cobalt-indigo-plum checkmark
    draw_badge_checkmark(
        factory,
        ctx,
        cx,
        cy,
        radius,
        cos_y,
        cos_x,
        angle_z,
        D2D1_COLOR_F { r: 0.14, g: 0.22, b: 0.56, a: ga },
        D2D1_COLOR_F { r: 0.36, g: 0.18, b: 0.48, a: ga },
        false,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_badge_checkmark(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    cos_y: f32,
    cos_x: f32,
    angle_z: f32,
    col_a: D2D1_COLOR_F,
    col_b: D2D1_COLOR_F,
    soft: bool,
) {
    let (sz, cz) = angle_z.sin_cos();
    let tr = |ux: f32, uy: f32| {
        let x = ux * radius * 1.15 * cos_y;
        let y = -uy * radius * 1.15 * cos_x;
        D2D_POINT_2F {
            x: cx + x * cz - y * sz,
            y: cy + x * sz + y * cz,
        }
    };
    let p0 = tr(-0.245, 0.022);
    let p1 = tr(-0.065, -0.158);
    let p2 = tr(0.245, 0.152);
    let stroke_w = (radius * if soft { 0.18 } else { 0.15 }).max(2.0);
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    let Ok(style) = (unsafe {
        windows::Win32::Graphics::Direct2D::ID2D1Factory::CreateStrokeStyle(factory, &props, None)
    }) else {
        return;
    };
    let rt: &ID2D1RenderTarget = ctx;
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(p0, windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddLine(p1);
        sink.AddLine(p2);
        sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
        let _ = sink.Close();

        if !soft {
            // Subtle glass rim under checkmark
            if let Ok(glow) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.44 * col_a.a }, None) {
                ctx.DrawGeometry(&geom, &glow, stroke_w + 3.0, &style);
            }
        }
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: col_a },
            D2D1_GRADIENT_STOP { position: 1.0, color: col_b },
        ];
        if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let lprops = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p0, endPoint: p2 };
            if let Ok(br) = ctx.CreateLinearGradientBrush(&lprops, None, &col) {
                ctx.DrawGeometry(&geom, &br, stroke_w, &style);
            }
        }
    }
}

/// Validates that a URL is a safe `https://` release link with no quotes,
/// whitespace, or control characters.
fn is_safe_https_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with("https://")
        && trimmed.len() > "https://".len()
        && !trimmed
            .chars()
            .any(|c| c == '"' || c.is_whitespace() || c.is_control())
}

/// Validates and opens an HTTPS release URL via `%SystemRoot%\explorer.exe`
/// (zero network DLLs).
pub fn open_https_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    if !is_safe_https_release_url(trimmed) {
        return false;
    }
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let explorer = std::path::PathBuf::from(sys_root).join("explorer.exe");
    let app_w: Vec<u16> = explorer
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = format!("\"{}\" \"{}\"", explorer.display(), trimmed)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let si = windows::Win32::System::Threading::STARTUPINFOW {
        cb: std::mem::size_of::<windows::Win32::System::Threading::STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = windows::Win32::System::Threading::PROCESS_INFORMATION::default();
    unsafe {
        if windows::Win32::System::Threading::CreateProcessW(
            windows::core::PCWSTR(app_w.as_ptr()),
            windows::core::PWSTR(cmd_w.as_mut_ptr()),
            None,
            None,
            false,
            windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &si,
            &mut pi,
        )
        .is_ok()
        {
            let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
            let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scallop_contour_is_symmetric_and_closed() {
        let pts = scallop_unit_polygon();
        assert_eq!(pts.len(), 128);
        let (x0, y0) = pts[0];
        let (x64, y64) = pts[64];
        assert!((x0 + x64).abs() < 1e-3);
        assert!((y0 + y64).abs() < 1e-3);
        for &(x, y) in pts {
            let r = x.hypot(y);
            assert!(r > 0.65 && r < 1.10, "unexpected scallop radius {r}");
        }
    }

    #[test]
    fn update_notice_parses_and_dismisses_cleanly() {
        let raw = "version=9.9.9\ntitle_zh=新版发布\ntitle_en=New Release\nnotes_zh=line1\\nline2\ndownload_url=https://github.com/coolorfulpork/Daimon/releases\ndismissed=false\n";
        let mut n = UpdateNotice::parse_ini(raw).expect("parse notice");
        assert_eq!(n.version, "9.9.9");
        assert_eq!(n.notes(false), "line1\nline2");

        let dir = std::env::temp_dir().join(format!("daimon_notice_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(NOTICE_FILE), raw);
        assert!(UpdateNotice::load_pending(&dir).is_some());
        n.dismiss(&dir);
        assert!(UpdateNotice::load_pending(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrade_modal_hover_flip_respects_cooldown_and_settles() {
        let mut m = UpgradeModalState::new(UpdateNotice::reserved_preview());
        m.open = true;
        m.hits.primary_btn = RectF::new(100.0, 300.0, 200.0, 40.0);
        m.update_hover((150.0, 320.0));
        assert!(m.badges[0].rot_x.x < -6.0);
        let first_t = m.last_flip_t;
        m.step(0.1, (10.0, 10.0), true);
        m.update_hover((10.0, 10.0));
        m.update_hover((150.0, 320.0));
        assert_eq!(m.last_flip_t, first_t, "cooldown must block rapid re-flip");
        for _ in 0..160 {
            m.step(1.0 / 60.0, (10.0, 10.0), true);
        }
        assert!(m.badges[0].rot_x.x.abs() < 0.05);
    }

    #[test]
    fn release_url_validator_rejects_whitespace_quotes_and_control_chars() {
        assert!(is_safe_https_release_url(
            "https://github.com/coolorfulpork/Daimon/releases/tag/v1.0.0"
        ));
        assert!(!is_safe_https_release_url("http://github.com/coolorfulpork/Daimon"));
        assert!(!is_safe_https_release_url("https://"));
        assert!(!is_safe_https_release_url("https://example.com/a b"));
        assert!(!is_safe_https_release_url("https://example.com/a\tb"));
        assert!(!is_safe_https_release_url("https://example.com/a\nb"));
        assert!(!is_safe_https_release_url("https://example.com/\"x\""));
        assert!(!is_safe_https_release_url("https://example.com/\x00bad"));
    }
}
