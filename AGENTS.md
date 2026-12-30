# Forge — Repository Guidelines

Forge is a minimal, pure-CPU-rendered desktop terminal emulator targeting Linux X11 (`glibc 2.28+`, no hardware GPU required, Fcitx Chinese IME) with macOS support for local development and screenshot verification.

## Locked References (Never Improvise)

Every code architecture decision and UI element must trace directly to real reference source code or screenshots:

- **UI Layout, Chrome & Motion**: **Rex** (Superlogical) official 2× Dark/Light screenshots + local `merino-dark` / `merino-light` design tokens:
  - Collapsible left vertical tab sidebar (`186px`, pill active state, minimal bottom utility bar).
  - Rounded card split panes (`8px` radius, `1px` hairline border, `6px` gap over window canvas).
  - `32px` pane header bar (left: icon + title + muted cwd; right: hairline split-right / split-down / zoom / close buttons).
  - Inactive split panes dimmed (`inactivePaneFadeMode = both`); `bar` cursor.
  - Built-in themes strictly limited to 1 Dark/Light pair: **Merino Dark** & **Merino Light**.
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
