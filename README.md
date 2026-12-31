<div align="center">
  <img src="assets/forge.svg" width="72" height="72" alt="Forge" />
  <h1>Forge</h1>
  <p>轻量、原生的 Linux 终端，纯 CPU 渲染，无 GPU 与老旧系统同样流畅。</p>
  <p>
    <a href="https://github.com/wheelshed/forge/actions/workflows/ci.yml"><img src="https://github.com/wheelshed/forge/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License" /></a>
    <a href="https://github.com/wheelshed/forge/releases/latest"><img src="https://img.shields.io/github/v/release/wheelshed/forge?color=orange" alt="Release" /></a>
  </p>
  <p>
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/workspace-dark.png" />
      <source media="(prefers-color-scheme: light)" srcset="assets/workspace-light.png" />
      <img src="assets/workspace-dark.png" width="680" alt="Forge 分屏终端" />
    </picture>
  </p>
</div>

## 特点

- **原生轻量**：Rust 原生编写，压缩包约 5 MB；纯 CPU 渲染，不依赖 GPU，低配与云桌面同样流畅。
- **无边框与分屏**：隐藏原生系统标题栏，展开侧栏时终端顶满窗口顶部、窗控融入右上角分屏标题栏；支持侧栏与分割线拖拽调宽（双击均分）、单屏放大、细滚动条、右键菜单与非激活分屏柔暗。
- **字体与中文**：内置 `JetBrains Mono` 与 `Symbols Nerd Font`，支持在设置中一键切换本机等宽字体与行距；中文自动回退对齐，X11 采用 `zed-xim` 异步协议支持 Fcitx 行内预编辑与候选框跟随。
- **开箱即用**：默认采用 Winc 夜航 / 晴昼主题，内置多套浅/深色配色并支持跟随系统自动切换；支持 TUI 鼠标协议（SGR/X10）与备选屏滚轮、窗口尺寸记忆、选区自动复制与感知系统代理的应用内更新。

## 安装

```bash
curl -fsSL https://raw.githubusercontent.com/wheelshed/forge/main/install.sh | sh
```

卸载运行 `~/.local/bin/forge --uninstall`。支持 Linux `x86_64`（X11，`glibc 2.28+`），也提供 `.rpm` 与 `.tar.gz` 预编译包，见 [Releases](https://github.com/wheelshed/forge/releases/latest)。

## 快捷键

| 按键 | 作用 |
| --- | --- |
| `Ctrl+Shift+T` | 新建标签 |
| `Ctrl+Shift+D` / `Ctrl+Shift+E` | 向右 / 向下分屏 |
| `Ctrl+Shift+Z` | 放大 / 还原当前分屏 |
| `Ctrl+Shift+W` | 关闭当前分屏或标签 |
| `Ctrl+Shift+B` | 折叠 / 展开左侧标签栏 |
| `Alt+方向键` / `Ctrl+Shift+方向键` | 切换相邻分屏 |
| `Ctrl+Tab`、`Alt+1..9` | 切换标签 |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | 复制 / 粘贴 |
| `Ctrl+Shift+K` | 清空屏幕与历史回滚 |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` / `Ctrl+滚轮` | 调整 / 重置字号 |
| `Shift+PageUp` / `Shift+PageDown` | 翻看历史输出 |
| `Ctrl+,` | 打开或关闭设置 |

## 界面

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/settings-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/settings-light.png" />
    <img src="assets/settings-dark.png" width="680" alt="Forge 设置" />
  </picture>
</div>

## 鸣谢

Forge 的代码实现与界面交互参考了以下项目：

- [CPUI](https://github.com/DEEIX-AI/cpui)
- [Winc](https://github.com/DEEIX-AI/Winc)
- [Rex](https://www.superlogical.com/rex/)
- [Nex](https://github.com/huacnlee/nex)
- [ELYTerminal](https://github.com/ELY-Open-Source/ELYTerminal)
- [Ghostty](https://github.com/ghostty-org/ghostty)

## 许可

采用 [Apache License 2.0](LICENSE) 许可，内嵌字体遵循各自开源协议（见 `assets/fonts/`）。
