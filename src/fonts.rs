//! Font setup grounded in Ghostty (`src/font/embedded.zig`), ELYTerminal (`assets/fonts/`),
//! and Winc (`cpui-render` `FontSet`).
//!
//! - Terminal monospace defaults to embedded JetBrains Mono (4 faces) + Symbols Nerd Font Mono,
//!   with `cpui-render` automatically resolving CJK fallback through platform `fontconfig`.
//! - UI chrome font leaves `ui = []` (matching Winc) so the desktop's configured UI font is used.

use cpui_render::{FontSet, FontSpec};

const JB_REGULAR: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
const JB_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
const JB_ITALIC: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf");
const JB_BOLD_ITALIC: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf");
const SYMBOLS_NF: &[u8] = include_bytes!("../assets/fonts/SymbolsNerdFontMono-Regular.ttf");

/// Builds the `cpui_render::FontSet` for Forge.
///
/// When `custom_mono` is empty, uses the embedded JetBrains Mono family followed by
/// Symbols Nerd Font Mono. When `custom_mono` is configured, places it ahead of the embedded
/// fallback so missing glyphs (and Nerd symbols) still render cleanly.
pub fn build_font_set(custom_mono: &str) -> FontSet {
    let mut mono = Vec::with_capacity(6);
    for entry in custom_mono
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if entry.contains('/') || entry.ends_with(".ttf") || entry.ends_with(".otf") {
            mono.push(FontSpec::Path(entry.into()));
        } else {
            mono.push(FontSpec::Name(entry.to_string()));
        }
    }
    mono.push(FontSpec::Bytes(JB_REGULAR));
    mono.push(FontSpec::Bytes(JB_BOLD));
    mono.push(FontSpec::Bytes(JB_ITALIC));
    mono.push(FontSpec::Bytes(JB_BOLD_ITALIC));
    mono.push(FontSpec::Bytes(SYMBOLS_NF));

    let mut set = FontSet::default();
    set.ui = Vec::new();
    set.mono = mono;
    set
}
