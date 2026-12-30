//! Rex Merino Dark & Merino Light color tokens.
//!
//! Values extracted verbatim from Rex's `SuperUI_SuperDesignTokens.bundle/.../themes.json`
//! (`merino-dark` and `merino-light`).

use cpui_render::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn palette(self) -> &'static Theme {
        match self {
            Self::Dark => &MERINO_DARK,
            Self::Light => &MERINO_LIGHT,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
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

    /// Blends `fg` toward `bg` by `amount` (0.0 = unchanged, 1.0 = bg), matching Rex's
    /// `Workspace.inactivePaneFadeMode = both`.
    pub fn dim_color(fg: Color, bg: Color, amount: f32) -> Color {
        fg.mix(bg, amount.clamp(0.0, 1.0))
    }
}

pub const MERINO_DARK: Theme = Theme {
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

pub const MERINO_LIGHT: Theme = Theme {
    is_dark: false,
    bg: rgb(246, 247, 249),
    sidebar: rgb(236, 238, 242),
    raised: rgb(250, 251, 252),
    pane_inactive: rgb(248, 249, 251),
    term_bg: rgb(255, 255, 255),
    border: rgb(231, 233, 235),
    border_strong: rgb(209, 210, 213),
    hover: rgba(31, 35, 40, 11),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merino_tokens() {
        assert_eq!(ThemeMode::Dark.toggle(), ThemeMode::Light);
        assert!(ThemeMode::Dark.palette().is_dark);
        assert!(!ThemeMode::Light.palette().is_dark);
        assert_eq!(MERINO_DARK.indexed_color(1), MERINO_DARK.ansi[1]);
    }
}
