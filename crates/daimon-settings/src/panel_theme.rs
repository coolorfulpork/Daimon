// SPDX-License-Identifier: Apache-2.0
//! Glass theme palettes fused from PanelUI translucency metrics and Daimon IME's
//! three curated skins (`crimson_obsidian`, `amethyst_night`, `ivory_gold`).

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiSkin {
    #[default]
    CrimsonObsidian,
    AmethystNight,
    IvoryGold,
}

impl UiSkin {
    pub fn from_id(id: &str) -> Self {
        match id.trim() {
            "amethyst_night" | "lunar_frost" => Self::AmethystNight,
            "ivory_gold" | "aurelia_gold" => Self::IvoryGold,
            _ => Self::CrimsonObsidian,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::CrimsonObsidian => "crimson_obsidian",
            Self::AmethystNight => "amethyst_night",
            Self::IvoryGold => "ivory_gold",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::CrimsonObsidian => "绯黑·血月",
            Self::AmethystNight => "紫黑·幽月",
            Self::IvoryGold => "白金·圣月",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::CrimsonObsidian => Self::AmethystNight,
            Self::AmethystNight => Self::IvoryGold,
            Self::IvoryGold => Self::CrimsonObsidian,
        }
    }

    pub fn mark_colors(self) -> ((u8, u8, u8), (u8, u8, u8)) {
        match self {
            Self::CrimsonObsidian => ((0xFF, 0xE2, 0xEA), (0xFF, 0x4E, 0x74)),
            Self::AmethystNight => ((0xF2, 0xE8, 0xFF), (0xC0, 0x98, 0xFF)),
            Self::IvoryGold => ((0xFF, 0xF0, 0xDC), (0xD6, 0x36, 0x56)),
        }
    }
}

#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    let alpha = if a < 0.0 {
        0.0
    } else if a > 1.0 {
        1.0
    } else {
        a
    };
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: alpha,
    }
}

#[inline]
pub const fn hex_rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    rgba(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
        a,
    )
}

#[inline]
pub const fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    let alpha = if a < 0.0 {
        0.0
    } else if a > 1.0 {
        1.0
    } else {
        a
    };
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: alpha,
    }
}

#[inline]
pub const fn fade(c: D2D1_COLOR_F, k: f32) -> D2D1_COLOR_F {
    with_alpha(c, c.a * k)
}

#[inline]
pub fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PanelTheme {
    pub night: bool,

    pub ink: D2D1_COLOR_F,
    pub ink2: D2D1_COLOR_F,
    pub ink3: D2D1_COLOR_F,
    pub hair: D2D1_COLOR_F,

    pub glass_top: D2D1_COLOR_F,
    pub glass_bot: D2D1_COLOR_F,
    pub glass_line: D2D1_COLOR_F,

    pub rail_line: D2D1_COLOR_F,
    pub rail_icon: D2D1_COLOR_F,
    pub rail_hover: D2D1_COLOR_F,
    pub rail_active: D2D1_COLOR_F,

    pub accent: D2D1_COLOR_F,
    pub accent_ink: D2D1_COLOR_F,
    pub accent_a: D2D1_COLOR_F,
    pub accent_b: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub accent_rim: D2D1_COLOR_F,
    pub gold: D2D1_COLOR_F,
    pub knob: D2D1_COLOR_F,
    pub knob_on: D2D1_COLOR_F,

    pub track: D2D1_COLOR_F,
    pub row_hover: D2D1_COLOR_F,
    pub chip_bg: D2D1_COLOR_F,
    pub foot_bg: D2D1_COLOR_F,
    pub input_bg: D2D1_COLOR_F,
    pub card_top: D2D1_COLOR_F,
    pub card_bot: D2D1_COLOR_F,

    pub ripple: D2D1_COLOR_F,
    pub snow: D2D1_COLOR_F,
    pub hover_light_tint: D2D1_COLOR_F,

    pub success: D2D1_COLOR_F,
    pub success_bg: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_bg: D2D1_COLOR_F,
    pub wordmark_top: D2D1_COLOR_F,
    pub wordmark_bot: D2D1_COLOR_F,
    pub btn_top: D2D1_COLOR_F,
    pub btn_bot: D2D1_COLOR_F,
    pub btn_text: D2D1_COLOR_F,
}

impl PanelTheme {
    pub fn for_skin(skin: UiSkin) -> Self {
        match skin {
            UiSkin::CrimsonObsidian => Self {
                night: true,
                ink: hex_rgba(0xF6EFF2, 1.0),
                ink2: hex_rgba(0xBAAEB6, 1.0),
                ink3: hex_rgba(0x847882, 1.0),
                hair: rgba(255, 232, 240, 0.09),

                glass_top: rgba(22, 14, 24, 0.50),
                glass_bot: rgba(9, 6, 13, 0.38),
                glass_line: rgba(255, 234, 242, 0.26),

                rail_line: rgba(255, 234, 242, 0.24),
                rail_icon: rgba(248, 226, 236, 0.54),
                rail_hover: rgba(255, 228, 238, 0.11),
                rail_active: rgba(232, 62, 92, 0.22),

                accent: hex_rgba(0xE83E5C, 1.0),
                accent_ink: hex_rgba(0xFFDCE4, 1.0),
                accent_a: hex_rgba(0xFF6B8A, 1.0),
                accent_b: hex_rgba(0xC22848, 1.0),
                accent_soft: rgba(232, 62, 92, 0.18),
                accent_rim: rgba(255, 107, 138, 0.68),
                gold: hex_rgba(0xF0C070, 1.0),
                knob: hex_rgba(0xFAF4F6, 1.0),
                knob_on: hex_rgba(0xFFF8FA, 1.0),

                track: rgba(255, 232, 240, 0.14),
                row_hover: rgba(255, 236, 242, 0.055),
                chip_bg: rgba(255, 232, 240, 0.09),
                foot_bg: rgba(6, 4, 9, 0.26),
                input_bg: rgba(12, 8, 16, 0.72),
                card_top: rgba(34, 22, 36, 0.54),
                card_bot: rgba(16, 11, 20, 0.44),

                ripple: rgba(255, 214, 226, 0.52),
                snow: rgba(255, 244, 248, 1.0),
                hover_light_tint: rgba(255, 228, 238, 1.0),

                success: hex_rgba(0x2ACC6E, 1.0),
                success_bg: rgba(42, 204, 110, 0.16),
                danger: hex_rgba(0xF45662, 1.0),
                danger_bg: rgba(244, 86, 98, 0.16),
                wordmark_top: hex_rgba(0xFFF5EC, 1.0),
                wordmark_bot: hex_rgba(0xF0A896, 1.0),
                btn_top: hex_rgba(0xF8D486, 1.0),
                btn_bot: hex_rgba(0xC2842E, 1.0),
                btn_text: hex_rgba(0x0E090E, 1.0),
            },
            UiSkin::AmethystNight => Self {
                night: true,
                ink: hex_rgba(0xF4F0FE, 1.0),
                ink2: hex_rgba(0xB4A9CC, 1.0),
                ink3: hex_rgba(0x7E7498, 1.0),
                hair: rgba(224, 210, 255, 0.09),

                glass_top: rgba(20, 15, 34, 0.50),
                glass_bot: rgba(8, 6, 17, 0.38),
                glass_line: rgba(232, 220, 255, 0.26),

                rail_line: rgba(232, 220, 255, 0.24),
                rail_icon: rgba(232, 222, 255, 0.54),
                rail_hover: rgba(226, 214, 255, 0.11),
                rail_active: rgba(166, 124, 255, 0.22),

                accent: hex_rgba(0xA67CFF, 1.0),
                accent_ink: hex_rgba(0xEAE0FF, 1.0),
                accent_a: hex_rgba(0xC6A8FF, 1.0),
                accent_b: hex_rgba(0x7E54E0, 1.0),
                accent_soft: rgba(166, 124, 255, 0.18),
                accent_rim: rgba(196, 162, 255, 0.70),
                gold: hex_rgba(0xF0C070, 1.0),
                knob: hex_rgba(0xF5F2FE, 1.0),
                knob_on: hex_rgba(0xFAF8FF, 1.0),

                track: rgba(226, 214, 255, 0.14),
                row_hover: rgba(226, 214, 255, 0.055),
                chip_bg: rgba(226, 214, 255, 0.09),
                foot_bg: rgba(5, 4, 12, 0.26),
                input_bg: rgba(10, 8, 22, 0.72),
                card_top: rgba(30, 22, 52, 0.54),
                card_bot: rgba(14, 10, 26, 0.44),

                ripple: rgba(224, 210, 255, 0.52),
                snow: rgba(242, 238, 255, 1.0),
                hover_light_tint: rgba(228, 218, 255, 1.0),

                success: hex_rgba(0x36D486, 1.0),
                success_bg: rgba(54, 212, 134, 0.16),
                danger: hex_rgba(0xF45E78, 1.0),
                danger_bg: rgba(244, 94, 120, 0.16),
                wordmark_top: hex_rgba(0xF8F2FF, 1.0),
                wordmark_bot: hex_rgba(0xBE9EFF, 1.0),
                btn_top: hex_rgba(0xF8D486, 1.0),
                btn_bot: hex_rgba(0xC2842E, 1.0),
                btn_text: hex_rgba(0x0B0814, 1.0),
            },
            UiSkin::IvoryGold => Self {
                night: false,
                ink: hex_rgba(0x1A171C, 1.0),
                ink2: hex_rgba(0x4A4246, 1.0),
                ink3: hex_rgba(0x685E60, 1.0),
                hair: rgba(34, 24, 20, 0.085),

                glass_top: rgba(255, 253, 248, 0.82),
                glass_bot: rgba(246, 239, 228, 0.62),
                glass_line: rgba(255, 255, 255, 0.90),

                rail_line: rgba(255, 255, 255, 0.88),
                rail_icon: rgba(52, 40, 44, 0.78),
                rail_hover: rgba(164, 118, 56, 0.10),
                rail_active: rgba(194, 40, 70, 0.14),

                accent: hex_rgba(0xC22846, 1.0),
                accent_ink: hex_rgba(0x8E1A32, 1.0),
                accent_a: hex_rgba(0xDC506A, 1.0),
                accent_b: hex_rgba(0x9E1E38, 1.0),
                accent_soft: rgba(194, 40, 70, 0.12),
                accent_rim: rgba(194, 40, 70, 0.58),
                gold: hex_rgba(0x986A20, 1.0),
                knob: hex_rgba(0xFFFFFF, 1.0),
                knob_on: hex_rgba(0xFFFFFF, 1.0),

                track: rgba(32, 26, 28, 0.13),
                row_hover: rgba(255, 255, 255, 0.44),
                chip_bg: rgba(255, 255, 255, 0.66),
                foot_bg: rgba(255, 250, 242, 0.34),
                input_bg: rgba(255, 252, 246, 0.88),
                card_top: rgba(255, 253, 249, 0.74),
                card_bot: rgba(244, 236, 224, 0.62),

                ripple: rgba(60, 40, 46, 0.28),
                snow: rgba(38, 44, 52, 1.0),
                hover_light_tint: rgba(255, 255, 255, 1.0),

                success: hex_rgba(0x168A4A, 1.0),
                success_bg: rgba(22, 138, 74, 0.12),
                danger: hex_rgba(0xBE2A3A, 1.0),
                danger_bg: rgba(190, 42, 58, 0.12),
                wordmark_top: hex_rgba(0x361C22, 1.0),
                wordmark_bot: hex_rgba(0xB47428, 1.0),
                btn_top: hex_rgba(0xDCAC52, 1.0),
                btn_bot: hex_rgba(0xAE7C28, 1.0),
                btn_text: hex_rgba(0xFFFAF0, 1.0),
            },
        }
    }
}
