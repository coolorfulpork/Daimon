// SPDX-License-Identifier: Apache-2.0
//! Reserved software upgrade dialog faithfully recreated from Leibox
//! `glass-badge-upgrade` in pure Rust + Direct2D 1.1 (zero WebGL/WebView2,
//! zero network DLLs).
//!
//! Reads optional `<data_dir>/update_notice.ini` so future release pipelines
//! can surface updates without adding network imports to `daimon-settings`.

use crate::emblem;
use crate::panel_math::{cubic_bezier, saturate, RectF};
use crate::panel_theme::{fade, lerp_color, PanelTheme, UiSkin};
use crate::panel_widgets::{
    draw_glass_sheen, draw_text_centered, fill_round_rect, fill_round_rect_vgrad,
    fill_sparkle_star4, soft_blob, stroke_round_rect,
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
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1RenderTarget,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINE_JOIN_ROUND,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_WRAP,
};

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
    pub mirror_url: String,
    pub source: String,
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
            mirror_url: String::new(),
            source: String::new(),
            dismissed: false,
            from_file: true,
        };
        for line in raw.trim_start_matches('\u{feff}').lines() {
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
                    if is_safe_https_release_url(v) {
                        n.download_url = v.to_owned();
                    }
                }
                "mirror_url" => {
                    if is_safe_https_release_url(v) {
                        n.mirror_url = v.to_owned();
                    }
                }
                "source" => n.source = v.to_owned(),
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
            mirror_url: String::new(),
            source: String::new(),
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
            "version={}\ntitle_zh={}\ntitle_en={}\nnotes_zh={}\nnotes_en={}\ndownload_url={}\nmirror_url={}\nsource={}\ndismissed=true\n",
            self.version,
            self.title_zh,
            self.title_en,
            self.notes_zh.replace('\n', "\\n"),
            self.notes_en.replace('\n', "\\n"),
            self.download_url,
            self.mirror_url,
            self.source,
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
    pub mirror_btn: RectF,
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
    cached_stroke: Option<ID2D1StrokeStyle>,
    cached_wrap_fmt: Option<(u32, IDWriteTextFormat)>,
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
                // 2: Top-right (warm accent, medium DOF blur)
                BadgeBody::new((1.94, 1.46), 0.48, 0.17, 0.98, true, 4.4),
                // 3: Bottom-left (medium DOF blur)
                BadgeBody::new((-2.10, -1.14), 0.43, 0.22, 0.94, false, 4.8),
                // 4: Right foreground close-up (clipped & heavy bokeh blur)
                BadgeBody::new((3.60, 0.20), 1.18, 0.10, 1.08, true, 9.0),
            ],
            cached_stroke: None,
            cached_wrap_fmt: None,
        }
    }

    fn ensure_stroke(&mut self, factory: &ID2D1Factory1) -> Option<ID2D1StrokeStyle> {
        if self.cached_stroke.is_none() {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            self.cached_stroke = unsafe {
                windows::Win32::Graphics::Direct2D::ID2D1Factory::CreateStrokeStyle(
                    factory, &props, None,
                )
                .ok()
            };
        }
        self.cached_stroke.clone()
    }

    fn ensure_wrap_fmt(&mut self, dwrite: &IDWriteFactory, font_px: f32) -> Option<IDWriteTextFormat> {
        let key = (font_px * 10.0).round() as u32;
        if let Some((k, ref fmt)) = self.cached_wrap_fmt {
            if k == key {
                return Some(fmt.clone());
            }
        }
        let fmt = unsafe {
            dwrite
                .CreateTextFormat(
                    windows::core::w!("Microsoft YaHei UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_px.max(9.0),
                    windows::core::w!("zh-cn"),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        }
        self.cached_wrap_fmt = Some((key, fmt.clone()));
        Some(fmt)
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
        skin: UiSkin,
        th: &PanelTheme,
        mark_bmp: Option<&ID2D1Bitmap>,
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
        let pal = modal_skin_palette(skin);
        let light = !th.night;
        let stroke_style = self.ensure_stroke(factory);
        let wrap_fmt = self.ensure_wrap_fmt(dwrite, 12.0 * s).unwrap_or_else(|| fmt_body.clone());

        // Backdrop scrim matching active theme mood
        fill_round_rect(
            ctx,
            p_rect,
            panel_radius,
            D2D1_COLOR_F {
                r: pal.scrim.r,
                g: pal.scrim.g,
                b: pal.scrim.b,
                a: pal.scrim.a * ma,
            },
        );

        let scale = 0.955 + 0.045 * ma;
        let cw = 420.0 * s * scale;
        let ch = 468.0 * s * scale;
        let slide_y = (1.0 - ma) * 8.0 * s;
        let card = RectF::new(
            p_rect.x + (p_rect.w - cw) * 0.5,
            p_rect.y + (p_rect.h - ch) * 0.5 + slide_y,
            cw,
            ch,
        );
        let cr = 24.0 * s;
        self.hits.card = card;

        // Ambient floating card shadow
        soft_blob(
            ctx,
            (card.x + card.w * 0.5, card.y + card.h * 0.5 + 16.0 * s),
            card.w * 0.56,
            D2D1_COLOR_F {
                r: pal.shadow.r,
                g: pal.shadow.g,
                b: pal.shadow.b,
                a: pal.shadow.a * ma,
            },
            14,
        );

        // Clip entire modal inside rounded 24px card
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

            // Card base fill directly from Daimon PanelTheme
            let card_bg_t = fade(th.card_top, (if light { 0.985 } else { 0.975 }) * ma);
            let card_bg_b = fade(th.card_bot, 0.99 * ma);
            fill_round_rect_vgrad(ctx, card, cr, card_bg_t, card_bg_b);
            draw_glass_sheen(factory, ctx, card, cr, th.night, ma * 0.72);

            // Upper 228px Daimon Hero Sanctuary Stage
            let stage_h = 228.0 * s * scale;
            let stage = RectF::new(card.x, card.y, card.w, stage_h);
            let sky_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: fade(pal.stage_top, ma) },
                D2D1_GRADIENT_STOP { position: 0.48, color: fade(pal.stage_mid, ma) },
                D2D1_GRADIENT_STOP { position: 1.0, color: fade(pal.stage_bot, ma) },
            ];
            if let Ok(col) = rt.CreateGradientStopCollection(&sky_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: stage.x + stage.w * 0.12, y: stage.y },
                    endPoint: D2D_POINT_2F { x: stage.x + stage.w * 0.65, y: stage.y + stage.h },
                };
                if let Ok(br) = ctx.CreateLinearGradientBrush(&props, None, &col) {
                    ctx.FillRectangle(&stage.to_d2d(), &br);
                }
            }

            // Central eclipse corona glow behind Hero badge
            let st_cx = stage.x + stage.w * 0.50;
            let st_cy = stage.y + stage.h * 0.51;
            let corona_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: fade(pal.corona, 0.30 * ma) },
                D2D1_GRADIENT_STOP { position: 0.55, color: fade(pal.corona, 0.08 * ma) },
                D2D1_GRADIENT_STOP { position: 1.0, color: fade(pal.corona, 0.0) },
            ];
            if let Ok(ccol) = rt.CreateGradientStopCollection(&corona_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let rprops = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: st_cx, y: st_cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: stage.w * 0.44,
                    radiusY: stage.h * 0.58,
                };
                if let Ok(rbr) = ctx.CreateRadialGradientBrush(&rprops, None, &ccol) {
                    ctx.FillRectangle(&stage.to_d2d(), &rbr);
                }
            }

            // Subtle twinkling 4-point Daimon stars inside the stage
            const STARS: &[(f32, f32, f32, f32)] = &[
                (0.14, 0.22, 4.2, 0.0),
                (0.28, 0.14, 3.0, 1.4),
                (0.84, 0.20, 4.5, 2.2),
                (0.76, 0.72, 3.2, 3.7),
                (0.18, 0.74, 2.8, 4.9),
                (0.64, 0.16, 2.5, 0.8),
            ];
            for &(fx, fy, sr, ph) in STARS {
                let tw = 0.38 + 0.62 * (0.5 + 0.5 * (self.elapsed * 2.1 + ph).sin());
                let r_out = sr * s * (0.85 + 0.22 * tw);
                fill_sparkle_star4(
                    factory,
                    ctx,
                    stage.x + stage.w * fx,
                    stage.y + stage.h * fy,
                    r_out,
                    r_out * 0.34,
                    fade(pal.star, 0.68 * tw * ma),
                );
            }

            // 5 Floating 3D Scalloped Crystal Badges (back -> hero -> right bokeh foreground)
            let sc_unit = 44.0 * s * scale;
            let order = [3usize, 2, 1, 0, 4];
            for idx in order {
                let b = &self.badges[idx];
                let pop = b.sc.x.clamp(0.0, 1.25);
                if pop <= 0.02 {
                    continue;
                }
                let bob = (self.elapsed * 1.45 + idx as f32 * 1.3).sin()
                    * if idx == 0 { 4.2 } else { 2.6 }
                    * s;
                let bx = st_cx + b.pos.0 * sc_unit;
                let by = st_cy - b.pos.1 * sc_unit - b.bounce_y.x * 16.0 * s + bob;
                let radius = 48.0 * s * scale * b.scale * pop;
                let cos_y = b.rot_y.x.cos().abs().max(0.24);
                let cos_x = b.rot_x.x.cos().abs().max(0.24);
                let angle_z = b.sway_z.x * 0.14 + (self.elapsed * 0.9 + idx as f32).sin() * 0.04;

                if idx == 0 {
                    // Breathing elliptical ground shadow matching active skin accent
                    let sh_k = (1.0 - (b.bounce_y.x * 0.28).clamp(0.0, 0.55)).clamp(0.45, 1.0);
                    soft_blob(
                        ctx,
                        (bx, stage.y + stage.h * 0.87),
                        radius * 0.72 * sh_k,
                        fade(pal.ground_shadow, (if light { 0.28 } else { 0.36 }) * sh_k * ma),
                        10,
                    );
                }

                draw_crystal_badge(
                    factory,
                    ctx,
                    bx,
                    by,
                    radius,
                    cos_y,
                    cos_x,
                    angle_z,
                    idx == 0,
                    b.warm,
                    if idx == 0 { self.pink_mix } else { 0.0 },
                    b.blur_sigma * s,
                    &pal,
                    if idx == 0 { mark_bmp } else { None },
                    stroke_style.as_ref(),
                    ma,
                );
            }

            // Soft mist fade into card body + Daimon star hairline divider
            let mist_h = stage.h * 0.22;
            let mist_r = D2D_RECT_F {
                left: stage.x,
                top: stage.y + stage.h - mist_h,
                right: stage.x + stage.w,
                bottom: stage.y + stage.h + 2.0,
            };
            let mist_col = fade(th.card_top, ma);
            if let Some(mg) = crate::panel_widgets::make_vgrad(
                ctx,
                mist_r.top,
                mist_r.bottom,
                fade(th.card_top, 0.0),
                mist_col,
            ) {
                ctx.FillRectangle(&mist_r, &mg);
            }
            if let Ok(diam_br) =
                ctx.CreateSolidColorBrush(&fade(th.accent_rim, 0.90 * ma), None)
            {
                emblem::draw_star_divider(
                    factory,
                    ctx,
                    card.x + 36.0 * s,
                    card.x + card.w - 36.0 * s,
                    stage.y + stage.h - 1.0 * s,
                    3.2 * s,
                    fade(th.hair, 0.88 * ma),
                    &diam_br,
                );
            }

            // Version pill below divider (with optional CDN/API source badge)
            let ver_text = if self.notice.source.is_empty() {
                format!("v{}", self.notice.version.trim_start_matches('v'))
            } else {
                format!(
                    "v{} · {}",
                    self.notice.version.trim_start_matches('v'),
                    self.notice.source
                )
            };
            let pill_w = (ver_text.chars().count() as f32 * 7.2 + 22.0).clamp(58.0, card.w - 64.0) * s;
            let pill_h = 20.0 * s;
            let pill_r = RectF::new(
                card.x + (card.w - pill_w) * 0.5,
                stage.y + stage.h + 10.0 * s,
                pill_w,
                pill_h,
            );
            fill_round_rect(ctx, pill_r, pill_h * 0.5, fade(th.chip_bg, ma));
            stroke_round_rect(ctx, pill_r, pill_h * 0.5, fade(th.accent_rim, 0.55 * ma), 0.9);
            draw_text_centered(
                ctx,
                dwrite,
                fmt_btn,
                &ver_text,
                pill_r,
                fade(th.accent, ma),
            );

            // Typography (Title + wrapping multi-line release notes)
            let body_y = pill_r.y + pill_r.h + 8.0 * s;
            let title_col = fade(th.ink, ma);
            let sub_col = fade(th.ink2, ma);
            draw_text_centered(
                ctx,
                dwrite,
                fmt_title,
                self.notice.title(en),
                RectF::new(card.x + 24.0 * s, body_y, card.w - 48.0 * s, 28.0 * s),
                title_col,
            );
            let notes_r = RectF::new(
                card.x + 28.0 * s,
                body_y + 32.0 * s,
                card.w - 56.0 * s,
                54.0 * s,
            );
            let notes_text = self.notice.notes(en);
            if !notes_text.is_empty() && sub_col.a > 0.002 {
                let wide: Vec<u16> = windows::core::HSTRING::from(notes_text).as_wide().to_vec();
                if let (Ok(layout), Ok(br)) = (
                    dwrite.CreateTextLayout(&wide, &wrap_fmt, notes_r.w.max(8.0), notes_r.h.max(8.0)),
                    ctx.CreateSolidColorBrush(&sub_col, None),
                ) {
                    let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                    let ny = if layout.GetMetrics(&mut m).is_ok() {
                        notes_r.y + (notes_r.h - m.height) * 0.5 - 0.5
                    } else {
                        notes_r.y
                    };
                    // wrap_fmt already uses DWRITE_TEXT_ALIGNMENT_CENTER, so draw at notes_r.x
                    // to center every line cleanly without double-shifting multi-line blocks.
                    ctx.DrawTextLayout(
                        D2D_POINT_2F { x: notes_r.x, y: ny },
                        &layout,
                        &br,
                        windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }

            // Stacked Primary + Secondary Action Buttons
            let btn_w = card.w - 52.0 * s;
            let btn_h = 40.0 * s * scale;
            let btn_x = card.x + 26.0 * s;
            let pri_y = card.y + card.h - 26.0 * s - btn_h * 2.0 - 9.0 * s;
            let sec_y = pri_y + btn_h + 9.0 * s;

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

            let btn_rad = 11.0 * s;
            fill_round_rect_vgrad(ctx, pri_r, btn_rad, fade(th.btn_top, ma), fade(th.btn_bot, ma));
            if self.primary_glow_alpha > 0.01 {
                let gx = pri_r.x + pri_r.w * self.primary_glow_x.x.clamp(0.0, 1.0);
                let gy = pri_r.y + pri_r.h * 0.5;
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: fade(pal.cta_a, 0.85 * self.primary_glow_alpha * ma) },
                    D2D1_GRADIENT_STOP { position: 0.42, color: fade(pal.cta_b, 0.72 * self.primary_glow_alpha * ma) },
                    D2D1_GRADIENT_STOP { position: 0.76, color: fade(pal.cta_c, 0.54 * self.primary_glow_alpha * ma) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: fade(pal.cta_c, 0.0) },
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
                fade(th.accent_rim, (0.58 + 0.34 * self.primary_glow_alpha) * ma),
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
                fade(th.btn_text, ma),
            );

            // Secondary row: optional Mirror Download button alongside `Not now` / `暂时不用`
            let has_mirror = self.notice.from_file && !self.notice.mirror_url.is_empty();
            if has_mirror {
                let half_w = (btn_w - 10.0 * s) * 0.5;
                let mir_r = RectF::new(btn_x, sec_y, half_w, btn_h);
                let dis_r = RectF::new(btn_x + half_w + 10.0 * s, sec_y, half_w, btn_h);
                self.hits.mirror_btn = mir_r;
                self.hits.secondary_btn = dis_r;

                let mir_hov = mir_r.contains(mouse.0, mouse.1);
                fill_round_rect(ctx, mir_r, btn_rad, fade(if mir_hov { th.row_hover } else { th.chip_bg }, ma));
                stroke_round_rect(ctx, mir_r, btn_rad, fade(th.accent_rim, (if mir_hov { 0.72 } else { 0.45 }) * ma), 1.0);
                draw_text_centered(
                    ctx,
                    dwrite,
                    fmt_btn,
                    if en { "Mirror Download" } else { "镜像加速下载" },
                    mir_r,
                    fade(th.accent, ma),
                );

                let sec_hov = dis_r.contains(mouse.0, mouse.1);
                fill_round_rect(ctx, dis_r, btn_rad, fade(if sec_hov { th.row_hover } else { th.chip_bg }, ma));
                stroke_round_rect(ctx, dis_r, btn_rad, fade(th.hair, ma), 1.0);
                draw_text_centered(
                    ctx,
                    dwrite,
                    fmt_btn,
                    if en { "Not now" } else { "暂时不用" },
                    dis_r,
                    fade(th.ink2, ma),
                );
            } else {
                self.hits.mirror_btn = RectF::new(0.0, 0.0, 0.0, 0.0);
                let sec_hov = sec_r.contains(mouse.0, mouse.1);
                let sec_bg = fade(if sec_hov { th.row_hover } else { th.chip_bg }, ma);
                fill_round_rect(ctx, sec_r, btn_rad, sec_bg);
                stroke_round_rect(ctx, sec_r, btn_rad, fade(th.hair, ma), 1.0);
                draw_text_centered(
                    ctx,
                    dwrite,
                    fmt_btn,
                    if en { "Not now" } else { "暂时不用" },
                    sec_r,
                    fade(th.ink2, ma),
                );
            }

            ctx.PopLayer();
            ManuallyDrop::drop(&mut lp.geometricMask);
            ManuallyDrop::drop(&mut lp.opacityBrush);
        }

        // Crisp 1px crystal outer card rim matching active skin
        stroke_round_rect(
            ctx,
            card,
            cr,
            fade(th.accent_rim, (if light { 0.42 } else { 0.36 }) * ma),
            1.1,
        );
    }
}

struct ModalPalette {
    scrim: D2D1_COLOR_F,
    shadow: D2D1_COLOR_F,
    stage_top: D2D1_COLOR_F,
    stage_mid: D2D1_COLOR_F,
    stage_bot: D2D1_COLOR_F,
    corona: D2D1_COLOR_F,
    star: D2D1_COLOR_F,
    ground_shadow: D2D1_COLOR_F,
    face_a: D2D1_COLOR_F,
    face_b: D2D1_COLOR_F,
    face_c: D2D1_COLOR_F,
    face_hover: D2D1_COLOR_F,
    extrude_a: D2D1_COLOR_F,
    extrude_b: D2D1_COLOR_F,
    rim_outer: D2D1_COLOR_F,
    warm_a: D2D1_COLOR_F,
    warm_b: D2D1_COLOR_F,
    symbol_a: D2D1_COLOR_F,
    symbol_b: D2D1_COLOR_F,
    cta_a: D2D1_COLOR_F,
    cta_b: D2D1_COLOR_F,
    cta_c: D2D1_COLOR_F,
}

fn c_rgb(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn modal_skin_palette(skin: UiSkin) -> ModalPalette {
    match skin {
        UiSkin::CrimsonObsidian => ModalPalette {
            scrim: c_rgb(0x04, 0x02, 0x05, 0.72),
            shadow: c_rgb(0x00, 0x00, 0x00, 0.64),
            stage_top: c_rgb(0x2B, 0x07, 0x0F, 1.0),
            stage_mid: c_rgb(0x14, 0x04, 0x0A, 1.0),
            stage_bot: c_rgb(0x07, 0x04, 0x07, 1.0),
            corona: c_rgb(0xD8, 0x10, 0x26, 1.0),
            star: c_rgb(0xFF, 0xD6, 0xDC, 1.0),
            ground_shadow: c_rgb(0xC6, 0x12, 0x26, 1.0),
            face_a: c_rgb(0x26, 0x07, 0x0F, 0.98),
            face_b: c_rgb(0x6B, 0x0C, 0x1D, 0.98),
            face_c: c_rgb(0xD4, 0x19, 0x2E, 0.98),
            face_hover: c_rgb(0xE8, 0xB8, 0x66, 0.98),
            extrude_a: c_rgb(0x78, 0x06, 0x14, 0.94),
            extrude_b: c_rgb(0xE0, 0x1B, 0x32, 0.94),
            rim_outer: c_rgb(0xFF, 0xD6, 0xDC, 0.90),
            warm_a: c_rgb(0x88, 0x14, 0x24, 0.85),
            warm_b: c_rgb(0xE8, 0xB8, 0x66, 0.85),
            symbol_a: c_rgb(0xFF, 0xE6, 0xEC, 0.98),
            symbol_b: c_rgb(0xE8, 0xB8, 0x66, 0.96),
            cta_a: c_rgb(0xFF, 0x4A, 0x62, 1.0),
            cta_b: c_rgb(0xE8, 0xB8, 0x66, 1.0),
            cta_c: c_rgb(0x82, 0x07, 0x15, 1.0),
        },
        UiSkin::AmethystNight => ModalPalette {
            scrim: c_rgb(0x06, 0x03, 0x0D, 0.70),
            shadow: c_rgb(0x00, 0x00, 0x00, 0.60),
            stage_top: c_rgb(0x24, 0x16, 0x42, 1.0),
            stage_mid: c_rgb(0x12, 0x0B, 0x24, 1.0),
            stage_bot: c_rgb(0x08, 0x05, 0x12, 1.0),
            corona: c_rgb(0xA6, 0x7C, 0xFF, 1.0),
            star: c_rgb(0xF8, 0xD4, 0x86, 1.0),
            ground_shadow: c_rgb(0xA6, 0x7C, 0xFF, 1.0),
            face_a: c_rgb(0x22, 0x14, 0x3E, 0.98),
            face_b: c_rgb(0x5E, 0x38, 0xAC, 0.98),
            face_c: c_rgb(0xC6, 0xA8, 0xFF, 0.98),
            face_hover: c_rgb(0xF8, 0xD4, 0x86, 0.98),
            extrude_a: c_rgb(0x48, 0x24, 0x90, 0.94),
            extrude_b: c_rgb(0xA6, 0x7C, 0xFF, 0.94),
            rim_outer: c_rgb(0xEA, 0xE0, 0xFF, 0.90),
            warm_a: c_rgb(0x6E, 0x48, 0xC8, 0.85),
            warm_b: c_rgb(0xF8, 0xD4, 0x86, 0.85),
            symbol_a: c_rgb(0xF4, 0xEE, 0xFF, 0.98),
            symbol_b: c_rgb(0xF8, 0xD4, 0x86, 0.96),
            cta_a: c_rgb(0xE8, 0xDC, 0xFF, 1.0),
            cta_b: c_rgb(0xF8, 0xD4, 0x86, 1.0),
            cta_c: c_rgb(0x7E, 0x54, 0xE0, 1.0),
        },
        UiSkin::IvoryGold => ModalPalette {
            scrim: c_rgb(0x2C, 0x22, 0x14, 0.34),
            shadow: c_rgb(0x4A, 0x34, 0x18, 0.22),
            stage_top: c_rgb(0xF7, 0xEC, 0xDA, 1.0),
            stage_mid: c_rgb(0xFB, 0xF6, 0xEC, 1.0),
            stage_bot: c_rgb(0xFF, 0xFD, 0xF9, 1.0),
            corona: c_rgb(0xD4, 0xA4, 0x4C, 1.0),
            star: c_rgb(0xC2, 0x28, 0x46, 1.0),
            ground_shadow: c_rgb(0xB6, 0x8A, 0x3E, 1.0),
            face_a: c_rgb(0xFF, 0xFB, 0xF2, 0.99),
            face_b: c_rgb(0xF0, 0xDA, 0xB8, 0.99),
            face_c: c_rgb(0xD8, 0xA8, 0x54, 0.99),
            face_hover: c_rgb(0xC2, 0x28, 0x46, 0.98),
            extrude_a: c_rgb(0xB6, 0x8A, 0x3E, 0.92),
            extrude_b: c_rgb(0x9E, 0x1E, 0x38, 0.92),
            rim_outer: c_rgb(0x7A, 0x56, 0x20, 0.88),
            warm_a: c_rgb(0xE8, 0xC8, 0x90, 0.85),
            warm_b: c_rgb(0xC2, 0x28, 0x46, 0.80),
            symbol_a: c_rgb(0x9E, 0x1E, 0x38, 0.96),
            symbol_b: c_rgb(0x7A, 0x56, 0x20, 0.96),
            cta_a: c_rgb(0xFF, 0xF3, 0xD4, 1.0),
            cta_b: c_rgb(0xDC, 0x50, 0x6A, 1.0),
            cta_c: c_rgb(0x9E, 0x1E, 0x38, 1.0),
        },
    }
}

/// Renders one scalloped 3D crystal badge themed for the active Daimon skin.
#[allow(clippy::too_many_arguments)]
fn draw_crystal_badge(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    cos_y: f32,
    cos_x: f32,
    angle_z: f32,
    is_hero: bool,
    warm: bool,
    accent_mix: f32,
    blur_sigma: f32,
    pal: &ModalPalette,
    mark_bmp: Option<&ID2D1Bitmap>,
    _stroke_style: Option<&ID2D1StrokeStyle>,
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
            (fade(pal.warm_a, alpha_base), fade(pal.warm_b, alpha_base))
        } else {
            (fade(pal.face_b, alpha_base), fade(pal.face_c, alpha_base))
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
        // Soft 4-point Daimon star inside satellite badges
        let st_alpha = (0.72 - blur_sigma * 0.036).clamp(0.24, 0.72) * ga;
        let st_r = radius * 0.34 * cos_y.max(0.4);
        fill_sparkle_star4(
            factory,
            ctx,
            cx,
            cy,
            st_r,
            st_r * 0.34,
            fade(pal.symbol_b, st_alpha),
        );
        return;
    }

    // Hero crisp 3D extruded crystal badge
    let depth_x = (1.0 - cos_y) * 9.0 + 1.5;
    let depth_y = 4.2 + (1.0 - cos_x) * 8.0;
    if let Some(extrude_g) = build_geom(radius * 1.01, depth_x * 0.45, depth_y * 0.58) {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: fade(pal.extrude_a, 0.92 * ga) },
            D2D1_GRADIENT_STOP { position: 1.0, color: fade(pal.extrude_b, 0.92 * ga) },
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
        let c_hi = lerp_color(
            fade(pal.face_c, ga),
            fade(pal.face_hover, ga),
            accent_mix * 0.52,
        );
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: fade(pal.face_a, ga) },
            D2D1_GRADIENT_STOP { position: 0.52, color: fade(pal.face_b, ga) },
            D2D1_GRADIENT_STOP { position: 1.0, color: c_hi },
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
            if let Ok(rim) = ctx.CreateSolidColorBrush(&fade(pal.rim_outer, 0.90 * ga), None) {
                ctx.DrawGeometry(&face_g, &rim, 1.5, None);
            }
        }
    }

    // Inner bevel ring
    if let Some(ring_g) = build_geom(radius * 0.90, 0.0, 0.0) {
        unsafe {
            if let Ok(br) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.54 * ga }, None) {
                ctx.DrawGeometry(&ring_g, &br, 1.0, None);
            }
        }
    }

    // Upper-left softbox specular
    unsafe {
        if let Ok(spec) = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.24 * ga }, None) {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - radius * 0.20 * cos_y, y: cy - radius * 0.34 * cos_x },
                    radiusX: radius * 0.44 * cos_y,
                    radiusY: radius * 0.18 * cos_x,
                },
                &spec,
            );
        }
    }

    // Hero emblem: crisp Daimon v1.5 mark bitmap (transformed with 3D cos_y/cos_x/angle_z)
    if is_hero {
        if let Some(bmp) = mark_bmp {
            let mw = radius * 1.18 * cos_y;
            let mh = radius * 1.18 * cos_x;
            let dest = D2D_RECT_F {
                left: cx - mw * 0.5,
                top: cy - mh * 0.5,
                right: cx + mw * 0.5,
                bottom: cy + mh * 0.5,
            };
            unsafe {
                let mut prev = Matrix3x2::identity();
                ctx.GetTransform(&mut prev);
                let rot = Matrix3x2::rotation(angle_z.to_degrees(), cx, cy);
                ctx.SetTransform(&(rot * prev));
                ID2D1RenderTarget::DrawBitmap(
                    rt,
                    bmp,
                    Some(&dest),
                    ga,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                ctx.SetTransform(&prev);
            }
        } else {
            // Fallback beveled crescent + 4-point star seal
            let r_sm = radius * 0.22 * cos_y.min(cos_x);
            fill_sparkle_star4(
                factory,
                ctx,
                cx + radius * 0.16 * cos_y,
                cy - radius * 0.14 * cos_x,
                r_sm,
                r_sm * 0.34,
                fade(pal.symbol_b, ga),
            );
            let r_lg = radius * 0.42 * cos_y.min(cos_x);
            fill_sparkle_star4(
                factory,
                ctx,
                cx - radius * 0.08 * cos_y,
                cy + radius * 0.06 * cos_x,
                r_lg,
                r_lg * 0.34,
                fade(pal.symbol_a, ga),
            );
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
