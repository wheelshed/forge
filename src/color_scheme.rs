//! System dark/light color-scheme detection for `ThemeMode::System`.
//!
//! Reference: Winc (`crates/winc-app/src/color_scheme.rs`).
//! - On macOS, `winit` reports `Window::theme()` and `WindowEvent::ThemeChanged` natively.
//! - On Linux, probes XDG Desktop Portal (`org.freedesktop.appearance` / `color-scheme`) and
//!   falls back to GNOME/NDE `gsettings` (`color-scheme` and `gtk-theme`) without adding heavy
//!   D-Bus crates or breaking `glibc 2.28`.

#[cfg(all(unix, not(target_os = "macos")))]
use std::process::Command;

/// Detects whether the desktop currently prefers dark mode (`None` when unknown).
#[cfg(all(unix, not(target_os = "macos")))]
pub fn detect_system_dark() -> Option<bool> {
    if let Some(dark) = read_xdg_portal_color_scheme() {
        return Some(dark);
    }
    if let Some(dark) = read_gsettings_color_scheme() {
        return Some(dark);
    }
    read_gsettings_gtk_theme()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_xdg_portal_color_scheme() -> Option<bool> {
    let out = Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply=literal",
            "--dest=org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings.Read",
            "string:org.freedesktop.appearance",
            "string:color-scheme",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // XDG portal spec: 1 = prefer dark, 2 = prefer light, 0 = no preference.
    let val = text
        .split_whitespace()
        .rev()
        .find_map(|tok| tok.parse::<u32>().ok())?;
    match val {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_gsettings_color_scheme() -> Option<bool> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    if text.contains("prefer-dark") {
        Some(true)
    } else if text.contains("prefer-light") || text.contains("default") {
        Some(false)
    } else {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_gsettings_gtk_theme() -> Option<bool> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    let trimmed = text.trim().trim_matches('\'');
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.contains("dark"))
}
