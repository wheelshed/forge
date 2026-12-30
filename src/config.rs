//! Persistent TOML configuration (`~/.config/forge/config.toml`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::theme::ThemeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    #[default]
    Prompt,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeMode,
    /// Optional terminal monospace font name or path; empty uses embedded JetBrains Mono + Nerd Symbols.
    pub font_family: String,
    /// Terminal font point size (default 14.0, matching Rex).
    pub font_size: f32,
    /// Left vertical tab sidebar open on startup.
    pub sidebar_visible: bool,
    /// Left sidebar width in logical pixels (default 186.0, matching Rex).
    pub sidebar_width: f32,
    /// Optional shell override (empty uses `$SHELL` or `/bin/bash`).
    pub shell: String,
    /// Scrollback history line limit.
    pub scrollback: usize,
    /// Blinking bar cursor (750ms interval, matching Rex).
    pub cursor_blink: bool,
    /// Built-in GitHub updater behavior.
    pub update_mode: UpdateMode,
    /// Optional proxy override (e.g. `http://127.0.0.1:7897`); empty auto-detects system/env proxy.
    pub proxy: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            font_family: String::new(),
            font_size: 14.0,
            sidebar_visible: true,
            sidebar_width: 186.0,
            shell: String::new(),
            scrollback: 10_000,
            cursor_blink: true,
            update_mode: UpdateMode::Prompt,
            proxy: String::new(),
        }
    }
}

impl Config {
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
        cfg.sidebar_width = cfg.sidebar_width.clamp(140.0, 320.0);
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
