//! Multi-tab workspace holding Rex-style split pane trees.

use std::collections::HashMap;
use std::path::PathBuf;

use cpui_render::Rect;
use winit::event_loop::EventLoopProxy;

use crate::config::Config;
use crate::panes::{Axis, DividerKey, Layout, PaneId, Toward};
use crate::pty::{PtyPane, SpawnGrid, UserEvent};

pub struct Tab {
    pub layout: Layout,
    pub active_pane: PaneId,
    pub zoomed: Option<PaneId>,
}

impl Tab {
    pub fn pane_count(&self) -> usize {
        self.layout.order().len()
    }
}

pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    pub panes: HashMap<PaneId, PtyPane>,
    next_pane_id: PaneId,
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: 0,
            panes: HashMap::new(),
            next_pane_id: 1,
        }
    }

    fn alloc_pane_id(&mut self) -> PaneId {
        let id = self.next_pane_id;
        self.next_pane_id += 1;
        id
    }

    pub fn spawn_tab(
        &mut self,
        config: &Config,
        cwd: PathBuf,
        grid: SpawnGrid,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<PaneId, String> {
        let pane_id = self.alloc_pane_id();
        let pane = PtyPane::spawn(pane_id, config, cwd, grid, proxy)?;
        self.panes.insert(pane_id, pane);
        let tab = Tab {
            layout: Layout::Pane(pane_id),
            active_pane: pane_id,
            zoomed: None,
        };
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        Ok(pane_id)
    }

    pub fn split_pane(
        &mut self,
        target: PaneId,
        axis: Axis,
        config: &Config,
        grid: SpawnGrid,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<PaneId, String> {
        let cwd = self
            .panes
            .get_mut(&target)
            .map(|p| {
                p.refresh_cwd();
                p.cwd.clone()
            })
            .unwrap_or_else(default_cwd);
        let new_id = self.alloc_pane_id();
        let pane = PtyPane::spawn(new_id, config, cwd, grid, proxy)?;
        self.panes.insert(new_id, pane);

        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.zoomed = None;
            tab.layout.split(target, axis, new_id);
            tab.active_pane = new_id;
        }
        Ok(new_id)
    }

    /// Removes `pane_id` from whichever tab owns it.
    /// Returns `true` when the workspace has no tabs left and the window should close.
    pub fn close_pane(&mut self, pane_id: PaneId) -> bool {
        self.panes.remove(&pane_id);
        let Some(tab_idx) = self
            .tabs
            .iter()
            .position(|t| t.layout.order().contains(&pane_id))
        else {
            return self.tabs.is_empty();
        };

        let removed_from_split = self.tabs[tab_idx].layout.remove(pane_id);
        if removed_from_split {
            let tab = &mut self.tabs[tab_idx];
            if tab.zoomed == Some(pane_id) {
                tab.zoomed = None;
            }
            if tab.active_pane == pane_id {
                tab.active_pane = tab.layout.first_id();
            }
        } else {
            self.tabs.remove(tab_idx);
            if self.tabs.is_empty() {
                return true;
            }
            if tab_idx < self.active_tab {
                self.active_tab -= 1;
            } else if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            }
        }
        false
    }

    pub fn close_tab(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() {
            return self.tabs.is_empty();
        }
        let tab = self.tabs.remove(idx);
        for id in tab.layout.order() {
            self.panes.remove(&id);
        }
        if self.tabs.is_empty() {
            return true;
        }
        if idx < self.active_tab {
            self.active_tab -= 1;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        false
    }

    pub fn close_other_tabs(&mut self, keep_idx: usize) {
        if keep_idx >= self.tabs.len() || self.tabs.len() <= 1 {
            return;
        }
        let kept = self.tabs.swap_remove(keep_idx);
        for tab in self.tabs.drain(..) {
            for id in tab.layout.order() {
                self.panes.remove(&id);
            }
        }
        self.tabs.push(kept);
        self.active_tab = 0;
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active_tab)
    }

    pub fn active_pane_id(&self) -> Option<PaneId> {
        self.active_tab().map(|t| t.active_pane)
    }

    pub fn active_pane(&self) -> Option<&PtyPane> {
        let id = self.active_pane_id()?;
        self.panes.get(&id)
    }

    pub fn active_pane_mut(&mut self) -> Option<&mut PtyPane> {
        let id = self.active_pane_id()?;
        self.panes.get_mut(&id)
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active_tab = idx;
        }
    }

    pub fn move_tab(&mut self, idx: usize, delta: isize) {
        let len = self.tabs.len();
        if idx >= len {
            return;
        }
        let target = idx as isize + delta;
        if target < 0 || target as usize >= len {
            return;
        }
        let target = target as usize;
        self.tabs.swap(idx, target);
        if self.active_tab == idx {
            self.active_tab = target;
        } else if self.active_tab == target {
            self.active_tab = idx;
        }
    }

    pub fn clear_pane(&self, pane_id: PaneId) {
        if let Some(pane) = self.panes.get(&pane_id) {
            pane.clear_screen();
        }
    }

    pub fn select_all_pane(&self, pane_id: PaneId) {
        if let Some(pane) = self.panes.get(&pane_id) {
            pane.select_all();
        }
    }

    pub fn reset_pane(&self, pane_id: PaneId) {
        if let Some(pane) = self.panes.get(&pane_id) {
            pane.reset_terminal();
        }
    }

    pub fn focus_pane(&mut self, pane_id: PaneId) {
        if let Some(tab) = self.active_tab_mut()
            && tab.layout.order().contains(&pane_id)
        {
            tab.active_pane = pane_id;
        }
    }

    pub fn toggle_zoom(&mut self, pane_id: PaneId) {
        if let Some(tab) = self.active_tab_mut() {
            if tab.pane_count() <= 1 {
                tab.zoomed = None;
                return;
            }
            if tab.zoomed == Some(pane_id) {
                tab.zoomed = None;
            } else {
                tab.zoomed = Some(pane_id);
                tab.active_pane = pane_id;
            }
        }
    }

    pub fn resize_divider(&mut self, key: DividerKey, share: f32) {
        if let Some(tab) = self.active_tab_mut() {
            tab.layout.resize(key, share);
        }
    }

    pub fn focus_neighbor(&mut self, area: Rect, gap: f32, toward: Toward) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.zoomed.is_some() {
            return;
        }
        if let Some(next) = tab.layout.neighbor(area, gap, tab.active_pane, toward) {
            tab.active_pane = next;
        }
    }

    pub fn tab_header(&self, tab: &Tab) -> (String, String) {
        let Some(pane) = self.panes.get(&tab.active_pane) else {
            return ("shell".into(), "~".into());
        };
        pane.tab_title_parts()
    }

    /// Builds a single-pane workspace demo (matches real first-launch experience) for screenshots.
    pub fn demo_single_pane_for_screenshot() -> Self {
        let mut ws = Self::new();
        let p1 = ws.alloc_pane_id();
        let mut ansi = String::new();
        for i in 1..=22 {
            ansi.push_str(&format!(
                "\x1b[38;5;242m[10:12:{i:02}]\x1b[0m \x1b[32mINFO\x1b[0m forge::pty: initialized pane session #{i}\r\n"
            ));
        }
        ansi.push_str(concat!(
            "\x1b[38;5;245m~/Projects/forge \x1b[38;5;75mmain\x1b[0m \x1b[38;5;114m❯\x1b[0m git status -sb\r\n",
            "\x1b[32m## main...origin/main\x1b[0m\r\n",
            " \x1b[32mM\x1b[0m src/app.rs\r\n",
            " \x1b[32mM\x1b[0m src/render.rs\r\n\r\n",
            "\x1b[38;5;245m~/Projects/forge \x1b[38;5;75mmain\x1b[0m \x1b[38;5;114m❯\x1b[0m "
        ));
        let pane = PtyPane::from_ansi_demo(p1, "zsh", "~/Projects/forge", 96, 30, ansi.as_bytes());
        ws.panes.insert(p1, pane);
        ws.tabs.push(Tab {
            layout: Layout::Pane(p1),
            active_pane: p1,
            zoomed: None,
        });
        ws.active_tab = 0;
        ws
    }

    /// Builds a realistic 3-pane split + multi-tab workspace for `--dump-screenshot`.
    pub fn demo_for_screenshot() -> Self {
        let mut ws = Self::new();

        let p1 = ws.alloc_pane_id();
        let p2 = ws.alloc_pane_id();
        let p3 = ws.alloc_pane_id();
        let p4 = ws.alloc_pane_id();
        let p5 = ws.alloc_pane_id();

        let mut pane1_ansi = String::new();
        for i in 1..=18 {
            pane1_ansi.push_str(&format!(
                "\x1b[38;5;242m   Compiling\x1b[0m crate-{i:02} v0.1.0\r\n"
            ));
        }
        pane1_ansi.push_str(concat!(
            "\x1b[38;5;245m~/Projects/forge \x1b[38;5;75mmain\x1b[0m \x1b[38;5;114m❯\x1b[0m git status -sb\r\n",
            "\x1b[32m## main...origin/main\x1b[0m\r\n",
            " \x1b[32mM\x1b[0m src/render.rs\r\n",
            " \x1b[32mM\x1b[0m src/x11/xim.rs\r\n",
            " \x1b[33m??\x1b[0m assets/fonts/JetBrainsMono-Regular.ttf\r\n\r\n",
            "\x1b[38;5;245m~/Projects/forge \x1b[38;5;75mmain\x1b[0m \x1b[38;5;114m❯\x1b[0m cargo test\r\n",
            "   \x1b[1;32mCompiling\x1b[0m forge v0.6.0 (/Users/mancuoj/Projects/forge)\r\n",
            "    \x1b[1;32mFinished\x1b[0m `test` profile [unoptimized] in 0.84s\r\n",
            "     \x1b[1;32mRunning\x1b[0m unittests src/main.rs\r\n\r\n",
            "running 6 tests\r\n",
            "test keys::tests::ctrl_codes_and_paste ... \x1b[32mok\x1b[0m\r\n",
            "test keys::tests::mouse_sgr_and_x10_encoding ... \x1b[32mok\x1b[0m\r\n",
            "test panes::tests::split_remove_and_navigate ... \x1b[32mok\x1b[0m\r\n",
            "test theme::tests::theme_registry_defaults_to_winc ... \x1b[32mok\x1b[0m\r\n\r\n",
            "\x1b[1m中文输入测试\x1b[0m: 纯 CPU 渲染 · Fcitx 预编辑 · 零 GPU 依赖\r\n",
            "┌──────────────┬────────────┬──────────────┐\r\n",
            "│ 渲染后端     │ 最低 glibc │ 默认字体     │\r\n",
            "├──────────────┼────────────┼──────────────┤\r\n",
            "│ cpui-render  │ 2.28       │ JetBrains    │\r\n",
            "└──────────────┴────────────┴──────────────┘\r\n\r\n",
            "\x1b[38;5;245m~/Projects/forge \x1b[38;5;75mmain\x1b[0m \x1b[38;5;114m❯\x1b[0m "
        ));

        let pane2_ansi = concat!(
            "\x1b[38;5;245m~/Projects/forge\x1b[0m \x1b[38;5;114m❯\x1b[0m cargo zigbuild -r\r\n",
            "  --target x86_64-unknown-linux-gnu.2.28\r\n\r\n",
            "   \x1b[32mCompiling\x1b[0m alacritty_terminal v0.26.0\r\n",
            "   \x1b[32mCompiling\x1b[0m cpui-render v0.4.3\r\n",
            "   \x1b[32mCompiling\x1b[0m zed-xim v0.4.0-zed\r\n",
            "   \x1b[32mCompiling\x1b[0m forge v0.1.0\r\n",
            "    \x1b[32mFinished\x1b[0m `release` in 14.2s\r\n\r\n",
            "\x1b[36mMax GLIBC:\x1b[0m 2.28 \x1b[32m✓\x1b[0m\r\n",
            "\x1b[36mPackage:\x1b[0m   forge-linux-x86_64.rpm\r\n"
        );

        let pane3_ansi = concat!(
            "\x1b[38;5;245m~/Projects/flint\x1b[0m \x1b[38;5;114m❯\x1b[0m git log -n 4 --oneline\r\n",
            "\x1b[33me3212df\x1b[0m fix: satisfy clippy as_chunks\r\n",
            "\x1b[33m8a9c410\x1b[0m release: v0.11.0\r\n",
            "\x1b[33m4f21b09\x1b[0m feat: clipboard history\r\n",
            "\x1b[33m19d8e02\x1b[0m chore: refresh screenshots\r\n\r\n",
            "\x1b[38;5;245m~/Projects/flint\x1b[0m \x1b[38;5;114m❯\x1b[0m "
        );

        ws.panes.insert(
            p1,
            PtyPane::from_ansi_demo(p1, "zsh", "~/Projects/forge", 60, 28, pane1_ansi.as_bytes()),
        );
        ws.panes.insert(
            p2,
            PtyPane::from_ansi_demo(
                p2,
                "zigbuild",
                "~/Projects/forge",
                42,
                14,
                pane2_ansi.as_bytes(),
            ),
        );
        ws.panes.insert(
            p3,
            PtyPane::from_ansi_demo(p3, "git", "~/Projects/flint", 42, 13, pane3_ansi.as_bytes()),
        );
        ws.panes.insert(
            p4,
            PtyPane::from_ansi_demo(p4, "nvim", "~/Projects/forge", 80, 24, b""),
        );
        ws.panes.insert(
            p5,
            PtyPane::from_ansi_demo(p5, "ssh dev-vm", "/media/vdc/Code", 80, 24, b""),
        );

        let mut layout = Layout::Pane(p1);
        layout.split(p1, Axis::Horizontal, p2);
        layout.resize((p1, p2), 0.58);
        layout.split(p2, Axis::Vertical, p3);
        layout.resize((p2, p3), 0.52);

        ws.tabs.push(Tab {
            layout,
            active_pane: p1,
            zoomed: None,
        });
        ws.tabs.push(Tab {
            layout: Layout::Pane(p4),
            active_pane: p4,
            zoomed: None,
        });
        ws.tabs.push(Tab {
            layout: Layout::Pane(p5),
            active_pane: p5,
            zoomed: None,
        });
        ws.active_tab = 0;
        ws
    }
}

pub fn default_cwd() -> PathBuf {
    std::env::current_dir()
        .ok()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_earlier_tab_preserves_active_tab() {
        let mut ws = Workspace::demo_for_screenshot();
        assert_eq!(ws.tabs.len(), 3);
        let tab1_pane = ws.tabs[1].active_pane;
        ws.select_tab(1);
        assert!(!ws.close_tab(0));
        assert_eq!(ws.active_tab, 0);
        assert_eq!(ws.active_pane_id(), Some(tab1_pane));
    }
}
