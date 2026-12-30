<div align="center">
  <img src="assets/forge.svg" width="72" height="72" alt="Forge" />
  <h1>Forge</h1>
  <p>更轻、更快的 Linux 桌面终端，基于 <a href="https://github.com/DEEIX-AI/cpui">CPUI</a> 纯 CPU 渲染。</p>
  <p>
    <a href="https://github.com/wheelshed/forge/actions/workflows/ci.yml"><img src="https://github.com/wheelshed/forge/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License" /></a>
    <a href="https://github.com/wheelshed/forge/releases/latest"><img src="https://img.shields.io/github/v/release/wheelshed/forge?color=orange" alt="Release" /></a>
  </p>
  <p>
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/workspace-dark.png" />
      <source media="(prefers-color-scheme: light)" srcset="assets/workspace-light.png" />
      <img src="assets/workspace-dark.png" width="760" alt="Forge 分屏终端" />
    </picture>
  </p>
</div>

## 特点

- **原生**：Rust 单文件编译，基于 `alacritty_terminal 0.26` 终端内核，原生支持 24 位真彩色、宽字符、滚动回看与剪贴板。
- **轻量**：预编译压缩包约 5.1 MB（已内嵌默认字体），纯 CPU 渲染、不占显存、不依赖 GPU 加速，主力机与无 GPU 云桌面都能流畅运行。
- **标签与分屏**：左侧可折叠垂直标签栏（折叠后切为顶部紧凑标签），右侧圆角卡片分屏，支持鼠标拖拽调宽、单屏放大与非激活分屏自动柔暗。
- **字体与中文输入**：内置 `JetBrains Mono` 四字重与 `Symbols Nerd Font Mono`，中文通过 `fontconfig` 自动回退并严格对齐全角两格；Linux X11 采用 `zed-xim` 异步协议，支持 Fcitx 行内预编辑与候选框跟随光标。
- **开箱即用**：仅内置 Merino 浅/深一对主题，提供可视化设置页，以及感知系统代理的 GitHub Releases 内置更新。

## 安装

```bash
curl -fsSL https://raw.githubusercontent.com/wheelshed/forge/main/install.sh | sh
```

卸载运行 `~/.local/bin/forge --uninstall`。也提供 `.rpm` 与 `.tar.gz` 预编译包，见 [Releases](https://github.com/wheelshed/forge/releases/latest)。

## 快捷键

| 按键（Linux / macOS） | 作用 |
| --- | --- |
| `Ctrl+Shift+T` / `Cmd+T` | 新建标签 |
| `Ctrl+Shift+D` / `Cmd+D` | 向右分屏 |
| `Ctrl+Shift+E` / `Cmd+Shift+D` | 向下分屏 |
| `Ctrl+Shift+Z` / `Cmd+Z` | 放大 / 还原当前分屏 |
| `Ctrl+Shift+W` / `Cmd+W` | 关闭当前分屏或标签 |
| `Ctrl+Shift+B` / `Cmd+B` | 折叠 / 展开左侧标签栏 |
| `Alt+方向键` / `Ctrl+Shift+方向键` | 切换相邻分屏 |
| `Ctrl+Tab`、`Alt+1..9` | 切换标签 |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | 复制 / 粘贴 |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | 调整 / 重置字号 |
| `Shift+PageUp` / `Shift+PageDown` | 翻看历史滚动缓冲区 |
| `Ctrl+,` / `Cmd+,` | 打开或关闭设置 |

## 界面

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/settings-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/settings-light.png" />
    <img src="assets/settings-dark.png" width="760" alt="Forge 设置" />
  </picture>
</div>

## 平台

| 平台 | 最低要求 | 说明 |
| --- | --- | --- |
| Linux `x86_64` | `glibc 2.28+` | 已验证；X11 异步中文输入基于 `zed-xim`（支持 Fcitx 候选框跟随） |

## 鸣谢

Forge 的代码实现、字体方案与界面交互参考了以下项目：

- [CPUI](https://github.com/DEEIX-AI/cpui)
- [Winc](https://github.com/DEEIX-AI/Winc)
- [Rex](https://www.superlogical.com/rex/)
- [Nex](https://github.com/huacnlee/nex)
- [ELYTerminal](https://github.com/ELY-Open-Source/ELYTerminal)
- [Ghostty](https://github.com/ghostty-org/ghostty)

## 许可

采用 [Apache License 2.0](LICENSE) 许可。内嵌字体分别遵循 [JetBrains Mono OFL](assets/fonts/LICENSE_OFL.txt) 与 [Nerd Fonts MIT](assets/fonts/LICENSE_NERD_FONTS.txt) 许可。
