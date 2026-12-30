//! Built-in Light & Dark themes, led by Winc («Winc 夜航» / «Winc 晴昼») plus curated companions.

use cpui_render::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn toggle_visual(self, system_dark: bool) -> Self {
        if self.is_dark(system_dark) {
            Self::Light
        } else {
            Self::Dark
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub is_dark: bool,
    #[allow(dead_code)]
    /// Outer window canvas (`--super-bg`).
    pub bg: Color,
    /// Left vertical tab sidebar (`--super-sidebar`).
    pub sidebar: Color,
    /// Raised surface such as active tab pill or modal (`--super-raised`).
    pub raised: Color,
    /// Inactive pane surface (`--super-pane`).
    pub pane_inactive: Color,
    /// Active terminal card background (`--super-term-bg`).
    pub term_bg: Color,
    /// Hairline card/control border (`--super-border`).
    pub border: Color,
    /// Stronger border for focused card/buttons (`--super-border-strong`).
    pub border_strong: Color,
    /// Subtle hover fill (`--super-hover`).
    pub hover: Color,
    /// Active selection/pill fill (`--super-selected`).
    pub selected: Color,
    /// Primary UI text (`--super-text`).
    pub text: Color,
    /// Secondary UI text such as cwd (`--super-text-secondary`).
    pub text_secondary: Color,
    /// Muted UI text (`--super-text-tertiary`).
    pub text_tertiary: Color,
    /// Accent color (`--super-accent`).
    pub accent: Color,
    /// Solid accent for buttons/badges (`--super-accent-solid`).
    pub accent_solid: Color,
    /// Foreground on solid accent (`--super-accent-on-solid`).
    pub accent_on_solid: Color,
    /// Subtle accent tint (`--super-accent-dim`).
    pub accent_dim: Color,
    /// Status colors.
    pub danger: Color,
    pub success: Color,
    /// Terminal foreground (`--super-tt-fg`).
    pub tt_fg: Color,
    /// Terminal cursor (`--super-tt-cursor`).
    pub tt_cursor: Color,
    /// Terminal selection background.
    pub tt_selection_bg: Color,
    /// 16 ANSI colors (`--super-tt-0` .. `--super-tt-15`).
    pub ansi: [Color; 16],
}

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    }
}

impl Theme {
    /// Resolves an xterm 256-color index (`0..=255`).
    pub fn indexed_color(&self, idx: u8) -> Color {
        match idx {
            0..=15 => self.ansi[idx as usize],
            16..=231 => {
                let n = idx - 16;
                let r = n / 36;
                let g = (n / 6) % 6;
                let b = n % 6;
                let chan = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
                rgb(chan(r), chan(g), chan(b))
            }
            232..=255 => {
                let v = 8 + (idx - 232) * 10;
                rgb(v, v, v)
            }
        }
    }

    pub fn dim_color(fg: Color, bg: Color, amount: f32) -> Color {
        fg.mix(bg, amount.clamp(0.0, 1.0))
    }
}

pub const LIGHT_THEMES: &[&Theme] = &[&WINC_DAY, &MERINO_LIGHT, &BUTTERCREAM_DINER, &COASTAL_LINEN];

pub const DARK_THEMES: &[&Theme] = &[&WINC_NIGHT, &MERINO_DARK, &ABYSSAL_TRENCH, &CATHODE_AMBER];

pub fn find_light(id: &str) -> &'static Theme {
    match id {
        "alpine-milk" => &ALPINE_MILK,
        _ => LIGHT_THEMES
            .iter()
            .copied()
            .find(|t| t.id == id)
            .unwrap_or(&WINC_DAY),
    }
}

pub fn find_dark(id: &str) -> &'static Theme {
    match id {
        "basalt-shore" => &BASALT_SHORE,
        _ => DARK_THEMES
            .iter()
            .copied()
            .find(|t| t.id == id)
            .unwrap_or(&WINC_NIGHT),
    }
}

/// «Winc 夜航» — unified WheelShed dark theme shared with Winc & Flint.
pub const WINC_NIGHT: Theme = Theme {
    id: "winc-night",
    name: "Winc 夜航",
    is_dark: true,
    bg: Color::hex(0x15171c),
    sidebar: Color::hex(0x1b1e24),
    raised: Color::hex(0x23262c),
    pane_inactive: Color::hex(0x191c22),
    term_bg: Color::hex(0x15171c),
    border: Color::hex(0x2e323a),
    border_strong: Color::hex(0x434956),
    hover: Color::hex(0x26292f),
    selected: Color::hex(0x263857),
    text: Color::hex(0xd4d8df),
    text_secondary: Color::hex(0x959ca8),
    text_tertiary: Color::hex(0x656c78),
    accent: Color::hex(0x78aef2),
    accent_solid: Color::hex(0x3d6fc4),
    accent_on_solid: Color::hex(0xffffff),
    accent_dim: Color::hex(0x23314a),
    danger: Color::hex(0xf07f7f),
    success: Color::hex(0x5fbfa0),
    tt_fg: Color::hex(0xd4d8df),
    tt_cursor: Color::hex(0x78aef2),
    tt_selection_bg: rgba(61, 111, 196, 92),
    ansi: [
        Color::hex(0x2c3038),
        Color::hex(0xf07f7f),
        Color::hex(0x75b18b),
        Color::hex(0xd7915c),
        Color::hex(0x78aef2),
        Color::hex(0xc28ec4),
        Color::hex(0x6ddad6),
        Color::hex(0xc5cbd4),
        Color::hex(0x7f8796),
        Color::hex(0xf59b9b),
        Color::hex(0x8ec9a3),
        Color::hex(0xe4a878),
        Color::hex(0x95c2f7),
        Color::hex(0xd4a9d6),
        Color::hex(0x8be6e2),
        Color::hex(0xeaecef),
    ],
};

/// «Winc 晴昼» — unified WheelShed light theme shared with Winc & Flint.
pub const WINC_DAY: Theme = Theme {
    id: "winc-day",
    name: "Winc 晴昼",
    is_dark: false,
    bg: Color::hex(0xf3f4f6),
    sidebar: Color::hex(0xf0f2f5),
    raised: Color::hex(0xf3f4f6),
    pane_inactive: Color::hex(0xf5f6f8),
    term_bg: Color::hex(0xfbfbfc),
    border: Color::hex(0xe2e4e8),
    border_strong: Color::hex(0xcbd0d9),
    hover: Color::hex(0xe8ebf0),
    selected: Color::hex(0xdae3f5),
    text: Color::hex(0x24272e),
    text_secondary: Color::hex(0x5c6370),
    text_tertiary: Color::hex(0x8a919e),
    accent: Color::hex(0x2b66d2),
    accent_solid: Color::hex(0x2b66d2),
    accent_on_solid: Color::hex(0xffffff),
    accent_dim: Color::hex(0xe5edfa),
    danger: Color::hex(0xc2373a),
    success: Color::hex(0x16805f),
    tt_fg: Color::hex(0x24272e),
    tt_cursor: Color::hex(0x2b66d2),
    tt_selection_bg: rgba(43, 102, 210, 56),
    ansi: [
        Color::hex(0x24272e),
        Color::hex(0xc2373a),
        Color::hex(0x1d691a),
        Color::hex(0x9a5d12),
        Color::hex(0x2b66d2),
        Color::hex(0x58309d),
        Color::hex(0x156686),
        Color::hex(0x5c6370),
        Color::hex(0x6b717d),
        Color::hex(0xd84a4d),
        Color::hex(0x268023),
        Color::hex(0xb4711e),
        Color::hex(0x3f7ae6),
        Color::hex(0x7246bc),
        Color::hex(0x1f7e9f),
        Color::hex(0x9aa0ab),
    ],
};

pub const MERINO_DARK: Theme = Theme {
    id: "merino-dark",
    name: "Merino Dark",
    is_dark: true,
    bg: rgb(12, 14, 17),
    sidebar: rgb(19, 21, 25),
    raised: rgb(30, 32, 35),
    pane_inactive: rgb(15, 19, 25),
    term_bg: rgb(13, 17, 23),
    border: rgb(46, 49, 53),
    border_strong: rgb(66, 69, 73),
    hover: rgba(230, 237, 243, 11),
    selected: rgba(230, 237, 243, 19),
    text: rgb(230, 237, 243),
    text_secondary: rgb(130, 135, 140),
    text_tertiary: rgb(102, 106, 111),
    accent: rgb(52, 133, 250),
    accent_solid: rgb(47, 129, 247),
    accent_on_solid: rgb(13, 17, 23),
    accent_dim: rgba(52, 133, 250, 39),
    danger: rgb(255, 123, 114),
    success: rgb(63, 185, 80),
    tt_fg: Color::hex(0xe6edf3),
    tt_cursor: Color::hex(0x2f81f7),
    tt_selection_bg: rgba(47, 129, 247, 88),
    ansi: [
        Color::hex(0x484f58),
        Color::hex(0xff7b72),
        Color::hex(0x3fb950),
        Color::hex(0xd29922),
        Color::hex(0x58a6ff),
        Color::hex(0xbc8cff),
        Color::hex(0x39c5cf),
        Color::hex(0xb1bac4),
        Color::hex(0x6e7681),
        Color::hex(0xffa198),
        Color::hex(0x56d364),
        Color::hex(0xe3b341),
        Color::hex(0x79c0ff),
        Color::hex(0xd2a8ff),
        Color::hex(0x56d4dd),
        Color::hex(0xffffff),
    ],
};

pub const ABYSSAL_TRENCH: Theme = Theme {
    id: "abyssal-trench",
    name: "Abyssal Trench",
    is_dark: true,
    bg: rgb(6, 16, 26),
    sidebar: rgb(13, 23, 32),
    raised: rgb(22, 32, 42),
    pane_inactive: rgb(10, 20, 29),
    term_bg: rgb(10, 20, 29),
    border: rgb(37, 50, 61),
    border_strong: rgb(56, 70, 82),
    hover: rgba(184, 205, 217, 12),
    selected: rgba(184, 205, 217, 22),
    text: rgb(184, 205, 217),
    text_secondary: rgb(118, 136, 148),
    text_tertiary: rgb(91, 107, 119),
    accent: rgb(79, 227, 193),
    accent_solid: rgb(79, 227, 193),
    accent_on_solid: rgb(6, 16, 26),
    accent_dim: rgba(79, 227, 193, 23),
    danger: rgb(226, 106, 106),
    success: rgb(82, 199, 154),
    tt_fg: Color::hex(0xb8cdd9),
    tt_cursor: Color::hex(0x4fe3c1),
    tt_selection_bg: rgba(79, 227, 193, 88),
    ansi: [
        Color::hex(0x0e1c29),
        Color::hex(0xe26a6a),
        Color::hex(0x52c79a),
        Color::hex(0xd4b25e),
        Color::hex(0x4a90c9),
        Color::hex(0x9179c9),
        Color::hex(0x3fbdc9),
        Color::hex(0x9db4c2),
        Color::hex(0x47606f),
        Color::hex(0xf18787),
        Color::hex(0x74dcb2),
        Color::hex(0xe6ca7f),
        Color::hex(0x6dabdd),
        Color::hex(0xab95dc),
        Color::hex(0x64d5df),
        Color::hex(0xdcebf3),
    ],
};

pub const BASALT_SHORE: Theme = Theme {
    id: "basalt-shore",
    name: "Basalt Shore",
    is_dark: true,
    bg: rgb(20, 24, 26),
    sidebar: rgb(27, 31, 33),
    raised: rgb(37, 40, 42),
    pane_inactive: rgb(24, 28, 30),
    term_bg: rgb(24, 28, 30),
    border: rgb(51, 56, 58),
    border_strong: rgb(70, 76, 78),
    hover: rgba(200, 211, 211, 10),
    selected: rgba(200, 211, 211, 18),
    text: rgb(200, 211, 211),
    text_secondary: rgb(135, 144, 144),
    text_tertiary: rgb(106, 114, 115),
    accent: rgb(127, 216, 196),
    accent_solid: rgb(127, 216, 196),
    accent_on_solid: rgb(20, 24, 26),
    accent_dim: rgba(127, 216, 196, 21),
    danger: rgb(221, 122, 114),
    success: rgb(124, 191, 160),
    tt_fg: Color::hex(0xc8d3d3),
    tt_cursor: Color::hex(0x7fd8c4),
    tt_selection_bg: rgba(127, 216, 196, 88),
    ansi: [
        Color::hex(0x1f2527),
        Color::hex(0xdd7a72),
        Color::hex(0x7cbfa0),
        Color::hex(0xd2b071),
        Color::hex(0x729fc0),
        Color::hex(0xa68fc0),
        Color::hex(0x66c2b5),
        Color::hex(0xa9b7b7),
        Color::hex(0x576466),
        Color::hex(0xea948d),
        Color::hex(0x97d5b7),
        Color::hex(0xe3c78e),
        Color::hex(0x8fb8d4),
        Color::hex(0xbcaad4),
        Color::hex(0x86d9cc),
        Color::hex(0xe5eded),
    ],
};

pub const CATHODE_AMBER: Theme = Theme {
    id: "cathode-amber",
    name: "Cathode Amber",
    is_dark: true,
    bg: rgb(20, 15, 8),
    sidebar: rgb(26, 22, 15),
    raised: rgb(36, 31, 24),
    pane_inactive: rgb(24, 19, 13),
    term_bg: rgb(24, 19, 13),
    border: rgb(58, 47, 30),
    border_strong: rgb(81, 67, 44),
    hover: rgba(240, 200, 138, 12),
    selected: rgba(240, 200, 138, 21),
    text: rgb(240, 200, 138),
    text_secondary: rgb(157, 130, 89),
    text_tertiary: rgb(124, 102, 69),
    accent: rgb(255, 182, 66),
    accent_solid: rgb(255, 182, 66),
    accent_on_solid: rgb(20, 15, 8),
    accent_dim: rgba(255, 182, 66, 24),
    danger: rgb(232, 118, 63),
    success: rgb(184, 168, 63),
    tt_fg: Color::hex(0xf0c88a),
    tt_cursor: Color::hex(0xffb642),
    tt_selection_bg: rgba(255, 182, 66, 88),
    ansi: [
        Color::hex(0x241a0e),
        Color::hex(0xe8763f),
        Color::hex(0xb8a83f),
        Color::hex(0xffb642),
        Color::hex(0xc98d4f),
        Color::hex(0xcf8a62),
        Color::hex(0xd4a852),
        Color::hex(0xcfa972),
        Color::hex(0x7a6238),
        Color::hex(0xf2925f),
        Color::hex(0xd0c05e),
        Color::hex(0xffcc70),
        Color::hex(0xdca86e),
        Color::hex(0xe2a67f),
        Color::hex(0xe7c077),
        Color::hex(0xffe8c2),
    ],
};

pub const MERINO_LIGHT: Theme = Theme {
    id: "merino-light",
    name: "Merino Light",
    is_dark: false,
    bg: rgb(246, 247, 249),
    sidebar: rgb(236, 238, 242),
    raised: rgb(250, 251, 252),
    pane_inactive: rgb(248, 249, 251),
    term_bg: rgb(255, 255, 255),
    border: rgb(231, 233, 235),
    border_strong: rgb(209, 210, 213),
    hover: rgba(31, 35, 40, 10),
    selected: rgba(31, 35, 40, 20),
    text: rgb(31, 35, 40),
    text_secondary: rgb(105, 109, 113),
    text_tertiary: rgb(135, 138, 142),
    accent: rgb(6, 103, 216),
    accent_solid: rgb(9, 105, 218),
    accent_on_solid: rgb(255, 255, 255),
    accent_dim: rgba(6, 103, 216, 31),
    danger: rgb(207, 34, 46),
    success: rgb(17, 99, 41),
    tt_fg: Color::hex(0x1f2328),
    tt_cursor: Color::hex(0x0969da),
    tt_selection_bg: rgba(9, 105, 218, 62),
    ansi: [
        Color::hex(0x24292f),
        Color::hex(0xcf222e),
        Color::hex(0x116329),
        Color::hex(0x9d5c00),
        Color::hex(0x0969da),
        Color::hex(0x8250df),
        Color::hex(0x1b7c83),
        Color::hex(0x6e7781),
        Color::hex(0x57606a),
        Color::hex(0xa40e26),
        Color::hex(0x1a7f37),
        Color::hex(0xc47a00),
        Color::hex(0x218bff),
        Color::hex(0xa475f9),
        Color::hex(0x3192aa),
        Color::hex(0x8c959f),
    ],
};

pub const ALPINE_MILK: Theme = Theme {
    id: "alpine-milk",
    name: "Alpine Milk",
    is_dark: false,
    bg: rgb(250, 250, 250),
    sidebar: rgb(240, 240, 240),
    raised: rgb(251, 252, 254),
    pane_inactive: rgb(250, 251, 253),
    term_bg: rgb(250, 251, 253),
    border: rgb(234, 235, 235),
    border_strong: rgb(211, 212, 214),
    hover: rgba(51, 57, 64, 12),
    selected: rgba(51, 57, 64, 22),
    text: rgb(51, 57, 64),
    text_secondary: rgb(105, 110, 116),
    text_tertiary: rgb(135, 139, 144),
    accent: rgb(45, 111, 177),
    accent_solid: rgb(54, 121, 189),
    accent_on_solid: rgb(255, 255, 255),
    accent_dim: rgba(45, 111, 177, 33),
    danger: rgb(187, 69, 61),
    success: rgb(54, 122, 66),
    tt_fg: Color::hex(0x333940),
    tt_cursor: Color::hex(0x4a90d9),
    tt_selection_bg: rgba(54, 121, 189, 62),
    ansi: [
        Color::hex(0x333940),
        Color::hex(0xc94f46),
        Color::hex(0x4a9256),
        Color::hex(0xb28422),
        Color::hex(0x3d7cc9),
        Color::hex(0x8a5fb0),
        Color::hex(0x2e8fa0),
        Color::hex(0xd7dade),
        Color::hex(0x757d86),
        Color::hex(0xe0655b),
        Color::hex(0x58ab66),
        Color::hex(0xc9982e),
        Color::hex(0x5292dd),
        Color::hex(0xa075c6),
        Color::hex(0x3ba6b8),
        Color::hex(0xffffff),
    ],
};

pub const BUTTERCREAM_DINER: Theme = Theme {
    id: "buttercream-diner",
    name: "Buttercream Diner",
    is_dark: false,
    bg: rgb(251, 243, 221),
    sidebar: rgb(240, 233, 214),
    raised: rgb(253, 248, 235),
    pane_inactive: rgb(252, 246, 230),
    term_bg: rgb(252, 246, 230),
    border: rgb(236, 228, 206),
    border_strong: rgb(215, 205, 185),
    hover: rgba(77, 63, 51, 12),
    selected: rgba(77, 63, 51, 24),
    text: rgb(77, 63, 51),
    text_secondary: rgb(117, 103, 89),
    text_tertiary: rgb(145, 132, 116),
    accent: rgb(176, 72, 39),
    accent_solid: rgb(192, 84, 50),
    accent_on_solid: rgb(255, 255, 255),
    accent_dim: rgba(176, 72, 39, 32),
    danger: rgb(189, 59, 40),
    success: rgb(74, 116, 42),
    tt_fg: Color::hex(0x4d3f33),
    tt_cursor: Color::hex(0xd1603d),
    tt_selection_bg: rgba(192, 84, 50, 62),
    ansi: [
        Color::hex(0x4d3f33),
        Color::hex(0xc8432f),
        Color::hex(0x5c8a3c),
        Color::hex(0xac7c14),
        Color::hex(0x3f74a8),
        Color::hex(0xa2538c),
        Color::hex(0x38857a),
        Color::hex(0xecdfc2),
        Color::hex(0x8a7a68),
        Color::hex(0xe0553f),
        Color::hex(0x6fa24a),
        Color::hex(0xc79320),
        Color::hex(0x5089bf),
        Color::hex(0xb968a2),
        Color::hex(0x479e91),
        Color::hex(0xfffcf2),
    ],
};

pub const COASTAL_LINEN: Theme = Theme {
    id: "coastal-linen",
    name: "Coastal Linen",
    is_dark: false,
    bg: rgb(250, 246, 238),
    sidebar: rgb(239, 236, 229),
    raised: rgb(252, 250, 245),
    pane_inactive: rgb(251, 248, 242),
    term_bg: rgb(251, 248, 242),
    border: rgb(234, 231, 225),
    border_strong: rgb(210, 209, 205),
    hover: rgba(61, 70, 82, 13),
    selected: rgba(61, 70, 82, 24),
    text: rgb(61, 70, 82),
    text_secondary: rgb(101, 108, 116),
    text_tertiary: rgb(132, 137, 142),
    accent: rgb(18, 117, 138),
    accent_solid: rgb(32, 128, 150),
    accent_on_solid: rgb(255, 255, 255),
    accent_dim: rgba(18, 117, 138, 33),
    danger: rgb(179, 74, 61),
    success: rgb(65, 118, 56),
    tt_fg: Color::hex(0x3d4652),
    tt_cursor: Color::hex(0x2f8fa6),
    tt_selection_bg: rgba(32, 128, 150, 62),
    ansi: [
        Color::hex(0x3d4652),
        Color::hex(0xc25547),
        Color::hex(0x57904d),
        Color::hex(0xac8125),
        Color::hex(0x3a74ad),
        Color::hex(0x91589a),
        Color::hex(0x2f8fa6),
        Color::hex(0xe3dccb),
        Color::hex(0x7a828c),
        Color::hex(0xd96a5a),
        Color::hex(0x68a95d),
        Color::hex(0xc39631),
        Color::hex(0x4c89c4),
        Color::hex(0xa86db1),
        Color::hex(0x3ba6bf),
        Color::hex(0xfefcf7),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_registry_defaults_to_winc() {
        assert_eq!(LIGHT_THEMES.len(), 4);
        assert_eq!(DARK_THEMES.len(), 4);
        assert!(ThemeMode::System.is_dark(true));
        assert!(!ThemeMode::System.is_dark(false));
        assert_eq!(find_dark("abyssal-trench").name, "Abyssal Trench");
        assert_eq!(find_light("buttercream-diner").name, "Buttercream Diner");
        assert_eq!(find_dark("unknown").id, "winc-night");
        assert_eq!(find_light("unknown").id, "winc-day");
    }
}
