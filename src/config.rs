//! Persistent TOML configuration (`~/.config/forge/config.toml`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::theme::{Theme, ThemeMode, find_dark, find_light};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    #[default]
    Prompt,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CursorStylePref {
    #[default]
    Bar,
    Block,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PanePadding {
    Compact,
    #[default]
    Normal,
    Relaxed,
}

impl PanePadding {
    pub fn xy(self) -> (f32, f32) {
        match self {
            Self::Compact => (6.0, 4.0),
            Self::Normal => (12.0, 6.0),
            Self::Relaxed => (18.0, 10.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Appearance mode: `system` (follow OS), `light`, or `dark`.
    pub theme: ThemeMode,
    /// Active theme ID used when appearance resolves to light.
    pub light_theme: String,
    /// Active theme ID used when appearance resolves to dark.
    pub dark_theme: String,
    /// Optional terminal monospace font name or path; empty uses embedded JetBrains Mono + Nerd Symbols.
    pub font_family: String,
    /// Terminal font point size (default 14.0, matching Rex).
    pub font_size: f32,
    /// Line height percentage (85..=180, default 105, matching Nex's `%` stepper).
    pub line_height_pct: u16,
    /// Default cursor shape (`bar`, `block`, `underline`).
    pub cursor_style: CursorStylePref,
    /// Blinking cursor (750ms interval, matching Rex).
    pub cursor_blink: bool,
    /// Automatically copy selected text to clipboard on mouse release (matching Nex).
    pub copy_on_select: bool,
    /// Inner terminal card padding preset (`compact`, `normal`, `relaxed`).
    pub pane_padding: PanePadding,
    /// Dim inactive split panes (`inactivePaneFadeMode` in Rex / Nex).
    pub fade_inactive: bool,
    /// Left vertical tab sidebar open on startup.
    pub sidebar_visible: bool,
    /// Left sidebar width in logical pixels (default 196.0).
    pub sidebar_width: f32,
    /// Remembered unmaximized window width in logical pixels.
    pub window_width: f32,
    /// Remembered unmaximized window height in logical pixels.
    pub window_height: f32,
    /// Whether the window was last left maximized.
    pub window_maximized: bool,
    /// Optional shell override (empty uses `$SHELL` or `/bin/bash`).
    pub shell: String,
    /// Scrollback history line limit.
    pub scrollback: usize,
    /// Built-in GitHub updater behavior.
    pub update_mode: UpdateMode,
    /// Optional proxy override (e.g. `http://127.0.0.1:7897`); empty auto-detects system/env proxy.
    pub proxy: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            light_theme: "winc-day".to_string(),
            dark_theme: "winc-night".to_string(),
            font_family: String::new(),
            font_size: 14.0,
            line_height_pct: 105,
            cursor_style: CursorStylePref::Bar,
            cursor_blink: true,
            copy_on_select: false,
            pane_padding: PanePadding::Normal,
            fade_inactive: true,
            sidebar_visible: true,
            sidebar_width: 196.0,
            window_width: 1120.0,
            window_height: 740.0,
            window_maximized: false,
            shell: String::new(),
            scrollback: 10_000,
            update_mode: UpdateMode::Prompt,
            proxy: String::new(),
        }
    }
}

impl Config {
    pub fn active_theme(&self, system_dark: bool) -> &'static Theme {
        if self.theme.is_dark(system_dark) {
            find_dark(&self.dark_theme)
        } else {
            find_light(&self.light_theme)
        }
    }

    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("forge")
            .join("config.toml")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut cfg: Self = toml::from_str(&raw).unwrap_or_default();
        cfg.font_size = cfg.font_size.clamp(9.0, 32.0);
        cfg.line_height_pct = cfg.line_height_pct.clamp(85, 180);
        cfg.sidebar_width = cfg.sidebar_width.clamp(150.0, 360.0);
        cfg.window_width = cfg.window_width.clamp(480.0, 4096.0);
        cfg.window_height = cfg.window_height.clamp(320.0, 2160.0);
        cfg.scrollback = cfg.scrollback.clamp(500, 100_000);
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, body).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
