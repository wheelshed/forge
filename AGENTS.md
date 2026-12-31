# Forge — Repository Guidelines

Forge is a minimal, pure-CPU-rendered desktop terminal emulator targeting Linux X11 (`glibc 2.28+`, no hardware GPU required, Fcitx Chinese IME) with macOS support for local development and screenshot verification.

## Locked References (Never Improvise)

Every code architecture decision and UI element must trace directly to real reference source code or screenshots:

- **视觉体系与控件规范（WheelShed 统一标准，与 Flint 对齐）**：对齐 **[CPUI](https://github.com/DEEIX-AI/cpui)** 原生控件几何与 **[Winc](https://github.com/DEEIX-AI/Winc)** 设计语言：
  - 8 套内置主题全部采用简洁两字中文名（底层 `id` 保持兼容）：默认「**夜航**」（`winc-night`，`#1B1E24` 侧栏 / `#15171C` 终端槽 / `#23262C` 分组卡 / `#263857` 淡蓝选中行 / OKLCH ANSI 语法色）与「**晴昼**」（`winc-day`，`#ECEEF2` 侧栏 / `#FBFBFC` 终端卡 / `#F3F4F6` 分组卡 / `#DAE3F5` 天蓝选中行），搭配浅色「素白 / 暖纸 / 海盐」与深色「玄墨 / 深海 / 琥珀」。
  - 控件几何与比例严格对齐 Winc / CPUI / Flint：`r=10` 设置弹窗、`r=8` 分组卡/终端卡/下拉浮层/右键菜单、`44px` 等高单行设置行、`h=28` 设置控件（按钮、分段选择器、步进器、`224×28` 下拉选择框，`r=6`，`10px / 14px` 水平内边距）、`r=4` 分段滑块、`36×20` 开关。
- **终端布局与交互骨架**：参考 **Rex** / **`huacnlee/nex`** 的高效终端布局：
  - 左侧垂直标签栏（`186px`，可折叠为顶栏）、圆角分屏卡（`r=8`、`8px` 间距、无 header 分隔线、非激活分屏柔暗）、右键菜单与两栏设置弹窗（仅保留可配置的 3 页：`通用` / `主题` / `终端`，不放只读快捷键页；「终端」页采用 `排版` + `光标与交互` 对称 3+3 卡片，字体使用下拉选择框）。
  - Linux 系统深浅色检测（`src/color_scheme.rs`，对齐 Winc）：XDG Desktop Portal（`dbus-send`）+ `gsettings` 回退；macOS 通过 `winit` `Window::theme()` / `ThemeChanged`。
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
  - `releases/latest` redirect check (zero API rate limit), corporate proxy detection (`gsettings`/env/config), `curl --progress-bar` live percentage with 302 redirect `100%` guard, `0o700` private cache dir (`~/.cache/forge/`), SHA-256 tarball self-replacement & RPM install, detached `process_group(0)` relauncher.
  - Single-line `当前版本` row with button-integrated update status & inline progress fill (`检查更新` / `已是最新` / `更新 vX.Y.Z` / `下载 42%` / `重启更新`), matched with the main window's accent update button.
  - `cargo-zigbuild` targeting `x86_64-unknown-linux-gnu.2.28`, `.tar.gz` + `.rpm` via `nfpm`, verified in `almalinux:8`.

## Verification Rules

- **版本规则（对齐 Flint）**：仅发布 `0.x.0` 版本（如 `v0.7.0` → `v0.8.0`），不发 `0.x.y` 小补丁版本。
- Always inspect rendered UI visually via `--dump-screenshot <path> [--theme dark|light] [--settings general|themes|terminal] [--font-dropdown]` (2× Retina offscreen PNG) before evaluating styling changes.
- Keep `cargo clippy --all-targets -- -D warnings` and `cargo test` clean.
