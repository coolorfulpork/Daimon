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

    pub fn display_name_for(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::CrimsonObsidian, false) => "绯黑·血月",
            (Self::AmethystNight, false) => "紫黑·幽月",
            (Self::IvoryGold, false) => "白金·圣月",
            (Self::CrimsonObsidian, true) => "Crimson Moon",
            (Self::AmethystNight, true) => "Amethyst Night",
            (Self::IvoryGold, true) => "Ivory Gold",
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
            Self::CrimsonObsidian => ((0xF8, 0xE6, 0xE8), (0xD8, 0x10, 0x26)),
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

    pub rail_hover: D2D1_COLOR_F,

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
                ink: hex_rgba(0xF8F1F2, 1.0),
                ink2: hex_rgba(0xC6B2B8, 1.0),
                ink3: hex_rgba(0x8E7A80, 1.0),
                hair: rgba(255, 224, 228, 0.09),

                glass_top: rgba(19, 9, 14, 0.78),
                glass_bot: rgba(5, 3, 6, 0.74),
                glass_line: rgba(232, 76, 98, 0.36),

                rail_hover: rgba(230, 38, 62, 0.14),

                accent: hex_rgba(0xE6223A, 1.0),
                accent_ink: hex_rgba(0xFFD8DE, 1.0),
                accent_a: hex_rgba(0xEC2E46, 1.0),
                accent_b: hex_rgba(0x8E0A1C, 1.0),
                accent_soft: rgba(226, 26, 52, 0.22),
                accent_rim: rgba(236, 46, 70, 0.76),
                gold: hex_rgba(0xECB866, 1.0),
                knob: hex_rgba(0xFAF4F5, 1.0),
                knob_on: hex_rgba(0xFFF8F9, 1.0),

                track: rgba(255, 220, 226, 0.13),
                row_hover: rgba(255, 224, 228, 0.06),
                chip_bg: rgba(255, 220, 226, 0.09),
                foot_bg: rgba(4, 2, 5, 0.52),
                input_bg: rgba(8, 4, 7, 0.86),
                card_top: rgba(24, 12, 16, 0.74),
                card_bot: rgba(10, 5, 8, 0.68),

                ripple: rgba(255, 178, 190, 0.50),
                hover_light_tint: rgba(255, 214, 220, 1.0),

                success: hex_rgba(0x2ACC6E, 1.0),
                success_bg: rgba(42, 204, 110, 0.16),
                danger: hex_rgba(0xF03E4E, 1.0),
                danger_bg: rgba(240, 62, 78, 0.18),
                wordmark_top: hex_rgba(0xFFF4F6, 1.0),
                wordmark_bot: hex_rgba(0xE2364A, 1.0),
                btn_top: hex_rgba(0xDC223A, 1.0),
                btn_bot: hex_rgba(0x820818, 1.0),
                btn_text: hex_rgba(0xFFF7F8, 1.0),
            },
            UiSkin::AmethystNight => Self {
                night: true,
                ink: hex_rgba(0xF4F0FE, 1.0),
                ink2: hex_rgba(0xBCB0D4, 1.0),
                ink3: hex_rgba(0x867AA2, 1.0),
                hair: rgba(224, 210, 255, 0.095),

                glass_top: rgba(24, 18, 46, 0.74),
                glass_bot: rgba(8, 6, 18, 0.70),
                glass_line: rgba(184, 154, 255, 0.42),

                rail_hover: rgba(196, 166, 255, 0.12),

                accent: hex_rgba(0xB28AFF, 1.0),
                accent_ink: hex_rgba(0xECE4FF, 1.0),
                accent_a: hex_rgba(0xCAADFF, 1.0),
                accent_b: hex_rgba(0x7E54E0, 1.0),
                accent_soft: rgba(178, 138, 255, 0.20),
                accent_rim: rgba(202, 172, 255, 0.74),
                gold: hex_rgba(0xF0C070, 1.0),
                knob: hex_rgba(0xF5F2FE, 1.0),
                knob_on: hex_rgba(0xFAF8FF, 1.0),

                track: rgba(226, 214, 255, 0.14),
                row_hover: rgba(226, 214, 255, 0.065),
                chip_bg: rgba(226, 214, 255, 0.095),
                foot_bg: rgba(6, 4, 14, 0.36),
                input_bg: rgba(12, 9, 26, 0.76),
                card_top: rgba(34, 24, 60, 0.62),
                card_bot: rgba(14, 10, 28, 0.54),

                ripple: rgba(224, 210, 255, 0.52),
                hover_light_tint: rgba(228, 218, 255, 1.0),

                success: hex_rgba(0x36D486, 1.0),
                success_bg: rgba(54, 212, 134, 0.16),
                danger: hex_rgba(0xF45E78, 1.0),
                danger_bg: rgba(244, 94, 120, 0.16),
                wordmark_top: hex_rgba(0xFAF5FF, 1.0),
                wordmark_bot: hex_rgba(0xC2A2FF, 1.0),
                btn_top: hex_rgba(0xF8D486, 1.0),
                btn_bot: hex_rgba(0xC2842E, 1.0),
                btn_text: hex_rgba(0x0B0814, 1.0),
            },
            UiSkin::IvoryGold => Self {
                night: false,
                ink: hex_rgba(0x1A151A, 1.0),
                ink2: hex_rgba(0x4E4448, 1.0),
                ink3: hex_rgba(0x6E6466, 1.0),
                hair: rgba(34, 24, 20, 0.085),

                glass_top: rgba(255, 253, 248, 0.88),
                glass_bot: rgba(244, 236, 224, 0.76),
                glass_line: rgba(184, 140, 66, 0.50),

                rail_hover: rgba(164, 118, 56, 0.11),

                accent: hex_rgba(0xC42A48, 1.0),
                accent_ink: hex_rgba(0x941C34, 1.0),
                accent_a: hex_rgba(0xDE546E, 1.0),
                accent_b: hex_rgba(0xA4203C, 1.0),
                accent_soft: rgba(196, 42, 72, 0.13),
                accent_rim: rgba(196, 42, 72, 0.62),
                gold: hex_rgba(0x986A20, 1.0),
                knob: hex_rgba(0xFFFFFF, 1.0),
                knob_on: hex_rgba(0xFFFFFF, 1.0),

                track: rgba(32, 26, 28, 0.13),
                row_hover: rgba(255, 255, 255, 0.50),
                chip_bg: rgba(255, 255, 255, 0.72),
                foot_bg: rgba(255, 250, 242, 0.42),
                input_bg: rgba(255, 252, 246, 0.90),
                card_top: rgba(255, 254, 250, 0.80),
                card_bot: rgba(244, 236, 224, 0.68),

                ripple: rgba(60, 40, 46, 0.28),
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
