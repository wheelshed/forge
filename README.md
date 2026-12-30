<p align="center">
  <img src="assets/icons/io.github.wheelshed.forge.svg" width="64" height="64" alt="Forge icon">
</p>

<h1 align="center">Forge</h1>

<p align="center">
  纯 CPU 渲染的极简桌面终端，面向无硬件 GPU 加速的 Linux X11 环境（<code>glibc 2.28+</code>），支持 Fcitx 中文输入与内置自更新。
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/forge-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/forge-light.png">
    <img src="assets/screenshots/forge-dark.png" alt="Forge workspace screenshot" width="900">
  </picture>
</p>

## 特性

- **零 GPU 依赖**：基于 `cpui-render` 纯 CPU 渲染，在虚拟显卡 / `llvmpipe` 云桌面下无 OpenGL/Vulkan 兼容问题。
- **Rex 风格布局与配色**：可折叠左侧垂直标签栏、圆角卡片分屏、非激活分屏柔暗、仅内置 `Merino Dark` / `Merino Light` 一对主题。
- **开箱即用字体**：内嵌 `JetBrains Mono`（四字重）与 `Symbols Nerd Font Mono`，中文通过 `fontconfig` 自动回退并严格对齐全角两格，也可在 `~/.config/forge/config.toml` 自定义覆盖。
- **Linux X11 中文输入**：采用 `zed-xim` + `x11rb` 异步 XIM 协议，支持 Fcitx 行内预编辑与候选框跟随光标。
- **内置更新**：支持代理自动识别、SHA-256 校验、用户目录静默更新 / 手动确认更新，以及 RPM 升级。

## 安装（Linux x86_64，glibc 2.28+）

用户目录安装（支持静默自动更新）：

```bash
curl -fsSL https://github.com/wheelshed/forge/releases/latest/download/forge-linux-x86_64.tar.gz \
  | tar -xz -C /tmp forge && /tmp/forge --install && rm -f /tmp/forge
```

RPM 安装（RHEL/CentOS/AlmaLinux 8 / NewStartOS）：

```bash
curl -fsSL -o /tmp/forge.rpm https://github.com/wheelshed/forge/releases/latest/download/forge-linux-x86_64.rpm
sudo rpm -Uvh /tmp/forge.rpm && rm -f /tmp/forge.rpm
```

## 常用快捷键

| 快捷键（Linux / macOS） | 动作 |
|---|---|
| `Ctrl+Shift+T` / `Cmd+T` | 新建标签 |
| `Ctrl+Shift+D` / `Cmd+D` | 向右分屏 |
| `Ctrl+Shift+E` / `Cmd+Shift+D` | 向下分屏 |
| `Ctrl+Shift+Z` / `Cmd+Z` | 放大 / 还原当前分屏 |
| `Ctrl+Shift+W` / `Cmd+W` | 关闭当前分屏或标签 |
| `Ctrl+Shift+B` / `Cmd+B` | 折叠 / 展开左侧标签栏 |
| `Alt+方向键` / `Ctrl+Shift+方向键` | 切换相邻分屏 |
| `Ctrl+Tab` / `Alt+1..9` | 切换标签 |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | 复制 / 粘贴 |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | 调整 / 重置字号 |
| `Ctrl+,` / `Cmd+,` | 打开设置与检查更新 |

## 参考致谢

- UI 布局、圆角分屏卡片与 `Merino` 主题配色参考 **Rex**（Superlogical）。
- 纯 CPU 渲染与 Linux X11 `zed-xim` 中文输入法架构参考 **Winc**（`DEEIX-AI/Winc`）。
- `alacritty_terminal 0.26` 终端内核、分屏树与按键编码参考 **ELYTerminal**（`ELY-Open-Source/ELYTerminal`）。
- 默认内嵌 `JetBrains Mono` + `Symbols Nerd Font` 字体方案参考 **Ghostty** 与 **WezTerm**。

## License

MIT（内嵌字体分别遵循 `assets/fonts/LICENSE_OFL.txt` 与 `assets/fonts/LICENSE_NERD_FONTS.txt`）。
