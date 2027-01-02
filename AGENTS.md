# Forge

- **目标**：Linux `x86_64`（`glibc 2.28+`、X11、`fcitx`、无 GPU 云桌面，纯 `cpui-render` + `winit`），产物 `.tar.gz` / `.rpm`；仅发 `0.x.0` 版本。
- **约束**：设置弹窗打开时隐藏底层侧栏/顶栏更新按钮；主界面仅下载失败时显示重试。
- **视觉验收**：改动 UI 必须用 `--scale 1 --ui-font "$HOME/.cache/wheelshed-audit-fonts/NotoSansCJKsc-Regular.otf"` 核验全状态（主界面/折叠顶栏/设置各页，深浅色）；通过后再用 `--scale 2` 刷新 `assets/*.png` 供 README 展示。
- **提交前**：`cargo clippy --all-targets -- -D warnings && cargo test`
