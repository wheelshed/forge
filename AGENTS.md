# Forge — Repository Guidelines

Forge is a minimal, pure-CPU-rendered desktop terminal emulator targeting Linux X11 (`glibc 2.28+`, no hardware GPU required, Fcitx Chinese IME) with macOS support for local development and screenshot verification.

## Locked References (Never Improvise)

Every code architecture decision and UI element must trace directly to real reference source code or screenshots:

- **UI Layout, Chrome & Motion**: **Rex** (Superlogical) real screenshots + **`huacnlee/nex`** (`tokens.ts`, `Sidebar.tsx`, `Panes.tsx`, `Toolbar.tsx`, `SettingsWindow.tsx`, `ThemesPage.tsx`) + local `merino-dark` / `merino-light` design tokens:
  - Seamless left vertical tab sidebar (`186px`, no hard divider line in comfortable mode, single-line `30px` full-capsule tab pills with dark green-`>_` badges and inline muted cwd, minimal top/bottom icon bars).
  - Rounded card split panes (`8px` radius, `8px` outer inset/gutter, unified pane surface with **no** dividing rule under the `32px` pane header, subtle glass-rim hairline border).
  - Active pane keeps the deepest dark ground; inactive split panes lift slightly (`+2.5%` white in dark) with dimmed header (`0.75`) and content (`0.18`).
  - Floating right-click context menus (`12px` radius, `28px` rows, grouped hairlines, right-aligned shortcut hints) for tabs and panes.
  - Two-column Rex Settings modal (`General` / `Themes` / `Terminal` / `Shortcuts`) with 3-way `System / Light / Dark` appearance selector, 8 verbatim Rex theme tiles (4 Light: `Merino Light`, `Alpine Milk`, `Buttercream Diner`, `Coastal Linen`; 4 Dark: `Merino Dark`, `Abyssal Trench`, `Basalt Shore`, `Cathode Amber`), live system monospace font switcher, line height %, cursor style, copy-on-select, pane padding, and `36×20` pill toggle switches.
  - Linux system dark/light detection (`src/color_scheme.rs`, matching Winc) via XDG Desktop Portal (`dbus-send`) + `gsettings` fallback; macOS via `winit` `Window::theme()` / `ThemeChanged`.
- **Default Fonts & Fallback**: **Ghostty** (`src/font/embedded.zig`) + **ELYTerminal** (`assets/fonts/`) + **Winc** (`cpui-render`):
  - Terminal default embeds `JetBrainsMono-{Regular,Bold,Italic,BoldItalic}.ttf` + `SymbolsNerdFontMono-Regular.ttf` via `FontSpec::Bytes`, with `cpui-render` system `fontconfig` CJK fallback and user config override.
  - UI chrome font leaves `FontSet.ui = []` (matching Winc) so `fontconfig` resolves the platform UI font.
- **CPU Rendering & Linux X11/Fcitx IME**: **Winc** (`DEEIX-AI/Winc`):
  - `cpui-render 0.4.3` (`Frame::cell_ascii_run` / `Frame::cell_char_in`) + `winit 0.30`.
  - Linux X11 async XIM via `zed-xim 0.4.0-zed` + `x11rb 0.13` (`src/x11/xim.rs`), matching Winc's `crates/winc-app/src/x11/xim.rs` for Fcitx inline preedit and candidate window placement.
- **VT / PTY & Split Tree**: **ELYTerminal** (`ELY-Open-Source/ELYTerminal`):
  - `alacritty_terminal 0.26` for VT100/xterm/24-bit color/wide CJK/scrollback/selection.
  - Binary split layout tree (`src/panes.rs`) and xterm key encoding (`src/keys.rs`).
- **Updater, Proxy & Packaging**: **Flint** (`wheelshed/flint`) + **Winc**:
  - `releases/latest` redirect check (zero API rate limit), corporate proxy detection (`gsettings`/env/config), SHA-256 tarball self-replacement & RPM install, detached `process_group(0)` relauncher.
  - `cargo-zigbuild` targeting `x86_64-unknown-linux-gnu.2.28`, `.tar.gz` + `.rpm` via `nfpm`, verified in `almalinux:8`.

## Verification Rules

- Always inspect rendered UI visually via `--dump-screenshot <path> [--theme dark|light]` (2× Retina offscreen PNG) before evaluating styling changes.
- Keep `cargo clippy --all-targets -- -D warnings` and `cargo test` clean.
