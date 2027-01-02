//! Main `winit` application handler integrating `cpui-render`, `Workspace`,
//! Linux X11 Fcitx `zed-xim`, clipboard, and built-in GitHub self-updater.

use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{NamedColor, Rgb};
use cpui_render::{Color, Rect, Renderer};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{
    CursorIcon, Icon as WindowIcon, ResizeDirection, Window, WindowAttributes, WindowId,
};

use crate::config::{Config, UpdateMode};
use crate::fonts::build_font_set;
use crate::install::detect_install_kind;
use crate::keys::{
    TermMouseButton, TermMouseGesture, encode_key, encode_mouse, encode_paste, shell_quote_path,
};
use crate::panes::{Axis, DividerHit, DividerKey, PaneId, Toward};
use crate::pty::{SpawnGrid, UserEvent};
use crate::render::{
    ContextMenu, ContextMenuKind, HitAction, HitMap, OUTER_GAP, RenderState, ScrollbarHit,
    SettingsPage, draw_window, grid_dimensions, share_from_pointer,
};
use crate::updater::{UpdateState, Updater};
use crate::workspace::{Workspace, default_cwd};

const BLINK_INTERVAL: Duration = Duration::from_millis(750);
const ICON_PNG: &[u8] = include_bytes!("../assets/forge-64.png");

fn load_window_icon() -> Option<WindowIcon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    WindowIcon::from_rgba(rgba, info.width, info.height).ok()
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| format!("无法创建事件循环: {e}"))?;
    let proxy = event_loop.create_proxy();
    let mut app = ForgeApp::new(proxy);
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("事件循环异常: {e}"))?;
    Ok(())
}

struct ForgeApp {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    config: Config,
    workspace: Workspace,
    updater: Updater,
    hits: HitMap,
    modifiers: ModifiersState,
    hover_pos: Option<(f32, f32)>,
    dragging_divider: Option<DividerHit>,
    dragging_sidebar: bool,
    dragging_scrollbar: Option<ScrollbarHit>,
    mouse_report_pane: Option<(PaneId, Rect, TermMouseButton)>,
    last_mouse_cell: Option<(usize, usize)>,
    selecting_pane: Option<(PaneId, Rect)>,
    last_click: Option<(Instant, (f32, f32), u8)>,
    last_titlebar_click: Option<(Instant, (f32, f32))>,
    last_divider_click: Option<(Instant, DividerKey)>,
    last_sidebar_edge_click: Option<Instant>,
    preedit: String,
    preedit_caret: usize,
    settings_open: bool,
    settings_page: SettingsPage,
    system_dark: bool,
    mono_fonts: Vec<String>,
    proxy_summary: Option<String>,
    font_dropdown_open: bool,
    font_list_scroll: f32,
    context_menu: Option<ContextMenu>,
    window_focused: bool,
    cursor_visible: bool,
    next_blink: Option<Instant>,
    need_redraw: bool,
    need_resize_sync: bool,
    clipboard: Option<arboard::Clipboard>,
    ime_allowed_sent: Option<bool>,
    ime_area_sent: Option<(Rect, f64)>,
    last_ime_pane: Option<PaneId>,
    last_reported_focus: Option<PaneId>,
    #[cfg(all(unix, not(target_os = "macos")))]
    xim_active: bool,
}

impl ForgeApp {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let config = Config::load();
        let updater = Updater::new(detect_install_kind());
        Self {
            proxy,
            window: None,
            renderer: None,
            config,
            workspace: Workspace::new(),
            updater,
            hits: HitMap::default(),
            modifiers: ModifiersState::empty(),
            hover_pos: None,
            dragging_divider: None,
            dragging_sidebar: false,
            dragging_scrollbar: None,
            mouse_report_pane: None,
            last_mouse_cell: None,
            selecting_pane: None,
            last_click: None,
            last_titlebar_click: None,
            last_divider_click: None,
            last_sidebar_edge_click: None,
            preedit: String::new(),
            preedit_caret: 0,
            settings_open: false,
            settings_page: SettingsPage::General,
            system_dark: true,
            mono_fonts: Vec::new(),
            proxy_summary: None,
            font_dropdown_open: false,
            font_list_scroll: 0.0,
            context_menu: None,
            window_focused: true,
            cursor_visible: true,
            next_blink: None,
            need_redraw: true,
            need_resize_sync: true,
            clipboard: None,
            ime_allowed_sent: None,
            ime_area_sent: None,
            last_ime_pane: None,
            last_reported_focus: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            xim_active: false,
        }
    }

    fn request_redraw(&mut self) {
        self.need_redraw = true;
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn reset_blink(&mut self) {
        self.cursor_visible = true;
        self.next_blink = if self.config.cursor_blink && self.window_focused {
            Some(Instant::now() + BLINK_INTERVAL)
        } else {
            None
        };
    }

    fn trigger_auto_update_check(&mut self) {
        let proxy = self.proxy.clone();
        self.updater
            .maybe_auto_check(self.config.proxy.clone(), move || {
                let _ = proxy.send_event(UserEvent::UpdaterTick);
            });
    }

    fn default_grid_size(&self) -> SpawnGrid {
        let cw = self.hits.cell_w.max(8.0);
        let lh = self.hits.line_h.max(16.0);
        let area = if self.hits.workspace_area.w > 40.0 {
            self.hits.workspace_area
        } else {
            Rect::new(0.0, 0.0, 900.0, 680.0)
        };
        let (cols, rows) = grid_dimensions(area, self.config.pane_padding, cw, lh);
        SpawnGrid {
            cols,
            rows,
            cell_w: cw.round() as u16,
            cell_h: lh.round() as u16,
        }
    }

    fn spawn_new_tab(&mut self) {
        let grid = self.default_grid_size();
        let cwd = self
            .workspace
            .active_pane_mut()
            .map(|p| {
                p.refresh_cwd();
                p.cwd.clone()
            })
            .unwrap_or_else(default_cwd);
        if let Err(err) = self
            .workspace
            .spawn_tab(&self.config, cwd, grid, self.proxy.clone())
        {
            eprintln!("[forge] {err}");
        }
        self.need_resize_sync = true;
        self.reset_blink();
        self.request_redraw();
    }

    fn split_pane(&mut self, pane_id: PaneId, axis: Axis) {
        let grid = self.default_grid_size();
        if let Err(err) = self
            .workspace
            .split_pane(pane_id, axis, &self.config, grid, self.proxy.clone())
        {
            eprintln!("[forge] {err}");
        }
        self.need_resize_sync = true;
        self.reset_blink();
        self.request_redraw();
    }

    fn sync_pane_sizes(&mut self) {
        let Some(tab) = self.workspace.active_tab() else {
            return;
        };
        let area = self.hits.workspace_area;
        if area.w < 40.0 || area.h < 40.0 {
            return;
        }
        let cw = self.hits.cell_w.max(6.0);
        let lh = self.hits.line_h.max(12.0);
        let rects = if let Some(zoom_id) = tab.zoomed {
            vec![(zoom_id, area)]
        } else {
            tab.layout.layout(area, OUTER_GAP).0
        };
        for (id, card) in rects {
            let (cols, rows) = grid_dimensions(card, self.config.pane_padding, cw, lh);
            if let Some(pane) = self.workspace.panes.get_mut(&id) {
                pane.resize(cols, rows, cw.round() as u16, lh.round() as u16);
            }
        }
        self.need_resize_sync = false;
    }

    fn sync_focus_reporting(&mut self) {
        let desired = if self.window_focused && !self.settings_open && self.context_menu.is_none() {
            self.workspace.active_pane_id()
        } else {
            None
        };
        if desired == self.last_reported_focus {
            return;
        }
        if let Some(old_id) = self.last_reported_focus
            && let Some(pane) = self.workspace.panes.get(&old_id)
            && pane.mode().contains(TermMode::FOCUS_IN_OUT)
        {
            pane.write_bytes(b"\x1b[O".to_vec());
        }
        if let Some(new_id) = desired
            && let Some(pane) = self.workspace.panes.get(&new_id)
            && pane.mode().contains(TermMode::FOCUS_IN_OUT)
        {
            pane.write_bytes(b"\x1b[I".to_vec());
        }
        self.last_reported_focus = desired;
    }

    fn sync_ime_spot(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let enabled = !self.settings_open && self.context_menu.is_none();
        let cursor_rect = self.hits.active_cursor_rect;
        let cur_pane = self.workspace.active_pane_id();
        let switched = self.last_ime_pane != cur_pane;
        self.last_ime_pane = cur_pane;

        if (!enabled || switched) && !self.preedit.is_empty() {
            self.preedit.clear();
            self.preedit_caret = 0;
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let prev_xim = self.xim_active;
            self.xim_active = crate::x11::xim::sync(window, enabled, cursor_rect, switched);
            if self.xim_active {
                self.ime_allowed_sent = None;
                self.ime_area_sent = None;
                return;
            }
            if prev_xim {
                self.ime_allowed_sent = None;
                self.ime_area_sent = None;
            }
        }

        // Cache IME state/area on macOS & Wayland fallback (aligned with CPUI `app/view.rs`) so
        // 750ms cursor blinks do not spam `set_ime_allowed` and flicker candidate windows.
        let changed = self.ime_allowed_sent != Some(enabled);
        if changed || switched {
            if switched && enabled {
                window.set_ime_allowed(false);
                self.ime_area_sent = None;
            }
            window.set_ime_allowed(enabled);
            self.ime_allowed_sent = Some(enabled);
            if changed {
                self.ime_area_sent = None;
            }
        }
        if enabled && let Some(cursor_rect) = cursor_rect {
            let sent = (cursor_rect, window.scale_factor());
            if self.ime_area_sent != Some(sent) {
                window.set_ime_cursor_area(
                    LogicalPosition::new(cursor_rect.x as f64, cursor_rect.y as f64),
                    LogicalSize::new(cursor_rect.w.max(2.0) as f64, cursor_rect.h.max(16.0) as f64),
                );
                self.ime_area_sent = Some(sent);
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn drain_xim_text(&mut self, event_loop: &ActiveEventLoop) {
        let events = self
            .window
            .as_ref()
            .map(|w| crate::x11::xim::take_text(w))
            .unwrap_or_default();
        for ev in events {
            match ev {
                crate::x11::xim::TextEvent::Commit(text) => {
                    self.handle_ime(Ime::Commit(text));
                }
                crate::x11::xim::TextEvent::Preedit(text, cursor) => {
                    self.handle_ime(Ime::Preedit(text, cursor));
                }
                crate::x11::xim::TextEvent::Returned(event, modifiers) => {
                    if !self.try_handle_shortcut(&event, modifiers, event_loop) {
                        self.dispatch_terminal_key(&event, modifiers);
                    }
                }
            }
        }
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn copy_selection(&mut self) {
        let Some(text) = self
            .workspace
            .active_pane()
            .and_then(|p| p.selection_to_string())
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if let Some(cb) = self.clipboard() {
            let _ = cb.set_text(text);
        }
    }

    fn paste_clipboard(&mut self) {
        let Some(text) = self.clipboard().and_then(|cb| cb.get_text().ok()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if let Some(pane) = self.workspace.active_pane() {
            let bracketed = pane.mode().contains(TermMode::BRACKETED_PASTE);
            pane.scroll_to_bottom();
            pane.write_bytes(encode_paste(&text, bracketed));
        }
        self.reset_blink();
        self.request_redraw();
    }

    fn adjust_font_size(&mut self, delta: f32) {
        self.config.font_size = (self.config.font_size + delta).clamp(9.0, 32.0);
        let _ = self.config.save();
        self.need_resize_sync = true;
        self.request_redraw();
    }

    fn active_theme(&self) -> &'static crate::theme::Theme {
        self.config.active_theme(self.system_dark)
    }

    fn sync_renderer_bg(&mut self) {
        let bg = self.active_theme().sidebar;
        if let Some(r) = self.renderer.as_mut() {
            r.set_background(bg);
        }
    }

    fn spawn_font_scan(&self) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let mut mono: Vec<String> = cpui_render::installed_fonts()
                .iter()
                .filter(|f| f.monospaced)
                .map(|f| f.name.clone())
                .collect();
            mono.dedup();
            let _ = proxy.send_event(UserEvent::FontsLoaded(mono));
        });
    }

    fn spawn_proxy_probe(&self) {
        let proxy = self.proxy.clone();
        let custom = self.config.proxy.clone();
        std::thread::spawn(move || {
            let resolved = crate::proxy::resolve(&custom);
            let _ = proxy.send_event(UserEvent::ProxyResolved(resolved.summary));
        });
    }

    fn probe_system_theme(&self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                if let Some(dark) = crate::color_scheme::detect_system_dark() {
                    let _ = proxy.send_event(UserEvent::SystemTheme(dark));
                }
            });
        }
    }

    fn apply_font_family(&mut self, family: String) {
        self.config.font_family = family;
        let _ = self.config.save();
        let fonts = build_font_set(&self.config.font_family);
        if let Some(r) = self.renderer.as_mut()
            && let Err(err) = r.set_fonts(&fonts)
        {
            eprintln!("[forge] 切换字体失败: {err}");
        }
        self.need_resize_sync = true;
        self.request_redraw();
    }

    fn set_appearance(&mut self, mode: crate::theme::ThemeMode) {
        self.config.theme = mode;
        let _ = self.config.save();
        self.sync_renderer_bg();
        self.request_redraw();
    }

    fn window_maximized(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.is_maximized())
    }

    fn persist_window_state(&mut self) {
        if let Some(w) = &self.window {
            #[cfg(all(unix, not(target_os = "macos")))]
            crate::x11::xim::close(w);
            let maximized = w.is_maximized();
            self.config.window_maximized = maximized;
            if !maximized {
                let scale = w.scale_factor() as f32;
                let size = w.inner_size();
                let lw = (size.width as f32 / scale).round();
                let lh = (size.height as f32 / scale).round();
                if lw >= 480.0 && lh >= 320.0 {
                    self.config.window_width = lw;
                    self.config.window_height = lh;
                }
            }
            let _ = self.config.save();
        }
    }

    fn scroll_pane_from_scrollbar(&self, sb: ScrollbarHit, y: f32) {
        let travel = (sb.track.h - sb.thumb_h).max(1.0);
        let top = (y - sb.track.y - sb.thumb_h * 0.5).clamp(0.0, travel);
        let ratio = top / travel;
        let target_offset = ((1.0 - ratio) * sb.history as f32).round() as usize;
        if let Some(pane) = self.workspace.panes.get(&sb.pane_id) {
            pane.set_scroll_offset(target_offset);
        }
    }

    fn send_mouse_to_pane(
        &self,
        pane_id: PaneId,
        grid: Rect,
        x: f32,
        y: f32,
        button: Option<TermMouseButton>,
        gesture: TermMouseGesture,
    ) -> bool {
        if self.modifiers.shift_key() {
            return false;
        }
        let Some(pane) = self.workspace.panes.get(&pane_id) else {
            return false;
        };
        let mode = pane.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        let (col, row, _) = self.pointer_to_cell(grid, x, y);
        let col = col.min(pane.cols.saturating_sub(1));
        let row = row.min(pane.rows.saturating_sub(1));
        if let Some(bytes) = encode_mouse(button, gesture, (col, row), self.modifiers, mode) {
            pane.write_bytes(bytes);
            return true;
        }
        false
    }

    fn edge_resize_direction(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        if self.settings_open
            || self.context_menu.is_some()
            || self.window_maximized()
            || self.dragging_divider.is_some()
            || self.dragging_sidebar
            || self.dragging_scrollbar.is_some()
            || self.selecting_pane.is_some()
            || self.mouse_report_pane.is_some()
        {
            return None;
        }
        // Keep titlebar & window control buttons clickable right up to their edges (CPUI `view.rs`).
        if matches!(
            self.hits.hit_action(x, y),
            Some(
                HitAction::WindowClose
                    | HitAction::WindowToggleMaximize
                    | HitAction::WindowMinimize
                    | HitAction::ToggleSidebar
                    | HitAction::NewTab
                    | HitAction::ToggleSettings
            )
        ) {
            return None;
        }
        let window = self.window.as_ref()?;
        let scale = window.scale_factor() as f32;
        let size = window.inner_size();
        let w = size.width as f32 / scale;
        let h = size.height as f32 / scale;
        let edge = 5.0;
        let corner = 12.0;

        let on_left = x < edge;
        let on_right = x > w - edge;
        let on_top = y < edge;
        let on_bottom = y > h - edge;

        if !(on_left || on_right || on_top || on_bottom) {
            return None;
        }

        let near_left = x < corner;
        let near_right = x > w - corner;
        let near_top = y < corner;
        let near_bottom = y > h - corner;

        Some(match (near_left, near_right, near_top, near_bottom) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            _ if on_top => ResizeDirection::North,
            _ if on_bottom => ResizeDirection::South,
            _ if on_left => ResizeDirection::West,
            _ => ResizeDirection::East,
        })
    }

    fn handle_action(&mut self, action: HitAction, event_loop: &ActiveEventLoop) {
        self.context_menu = None;
        match action {
            HitAction::TitlebarDrag(_) => {}
            HitAction::WindowMinimize => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            HitAction::WindowToggleMaximize => {
                if let Some(w) = &self.window {
                    let next = !w.is_maximized();
                    w.set_maximized(next);
                    self.config.window_maximized = next;
                    let _ = self.config.save();
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::WindowClose => {
                self.persist_window_state();
                event_loop.exit();
            }
            HitAction::ToggleSidebar => {
                self.config.sidebar_visible = !self.config.sidebar_visible;
                let _ = self.config.save();
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::NewTab => self.spawn_new_tab(),
            HitAction::SelectTab(idx) => {
                self.workspace.select_tab(idx);
                self.need_resize_sync = true;
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::CloseTab(idx) => {
                if self.workspace.close_tab(idx) {
                    self.persist_window_state();
                    event_loop.exit();
                    return;
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::CloseOtherTabs(idx) => {
                self.workspace.close_other_tabs(idx);
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::MoveTabUp(idx) => {
                self.workspace.move_tab(idx, -1);
                self.request_redraw();
            }
            HitAction::MoveTabDown(idx) => {
                self.workspace.move_tab(idx, 1);
                self.request_redraw();
            }
            HitAction::ToggleSettings => {
                self.settings_open = !self.settings_open;
                self.font_dropdown_open = false;
                if self.settings_open {
                    self.trigger_auto_update_check();
                    self.spawn_proxy_probe();
                }
                self.request_redraw();
            }
            HitAction::PaneBody(id) => {
                self.workspace.focus_pane(id);
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::PaneSplitRight(id) => self.split_pane(id, Axis::Horizontal),
            HitAction::PaneSplitDown(id) => self.split_pane(id, Axis::Vertical),
            HitAction::PaneZoom(id) => {
                self.workspace.toggle_zoom(id);
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::PaneClose(id) => {
                if self.workspace.close_pane(id) {
                    self.persist_window_state();
                    event_loop.exit();
                    return;
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::PaneCopy(id) => {
                self.workspace.focus_pane(id);
                self.copy_selection();
                self.request_redraw();
            }
            HitAction::PanePaste(id) => {
                self.workspace.focus_pane(id);
                self.paste_clipboard();
            }
            HitAction::PaneSelectAll(id) => {
                self.workspace.focus_pane(id);
                self.workspace.select_all_pane(id);
                self.request_redraw();
            }
            HitAction::PaneClear(id) => {
                self.workspace.clear_pane(id);
                self.request_redraw();
            }
            HitAction::PaneReset(id) => {
                self.workspace.reset_pane(id);
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::ScrollToBottom(id) => {
                if let Some(pane) = self.workspace.panes.get(&id) {
                    pane.scroll_to_bottom();
                }
                self.request_redraw();
            }
            HitAction::ContextDismiss => {
                self.request_redraw();
            }
            HitAction::SettingsClose => {
                self.settings_open = false;
                self.font_dropdown_open = false;
                self.request_redraw();
            }
            HitAction::SettingsNoop => {}
            HitAction::SettingsNav(page) => {
                self.settings_page = page;
                self.font_dropdown_open = false;
                self.request_redraw();
            }
            HitAction::SettingsAppearance(mode) => self.set_appearance(mode),
            HitAction::SettingsLightTheme(id) => {
                self.config.light_theme = id.to_string();
                if self.config.theme.is_dark(self.system_dark) {
                    self.config.theme = crate::theme::ThemeMode::Light;
                }
                let _ = self.config.save();
                self.sync_renderer_bg();
                self.request_redraw();
            }
            HitAction::SettingsDarkTheme(id) => {
                self.config.dark_theme = id.to_string();
                if !self.config.theme.is_dark(self.system_dark) {
                    self.config.theme = crate::theme::ThemeMode::Dark;
                }
                let _ = self.config.save();
                self.sync_renderer_bg();
                self.request_redraw();
            }
            HitAction::SettingsFontDropdownToggle => {
                self.font_dropdown_open = !self.font_dropdown_open;
                if self.font_dropdown_open {
                    self.font_list_scroll = 0.0;
                }
                self.request_redraw();
            }
            HitAction::SettingsFontDropdownClose => {
                if self.font_dropdown_open {
                    self.font_dropdown_open = false;
                    self.request_redraw();
                }
            }
            HitAction::SettingsFontFamily(idx) => {
                self.font_dropdown_open = false;
                let family = idx
                    .and_then(|i| self.mono_fonts.get(i))
                    .cloned()
                    .unwrap_or_default();
                self.apply_font_family(family);
            }
            HitAction::SettingsFontSmaller => self.adjust_font_size(-1.0),
            HitAction::SettingsFontLarger => self.adjust_font_size(1.0),
            HitAction::SettingsLineHeightSmaller => {
                self.config.line_height_pct = self.config.line_height_pct.saturating_sub(5).max(85);
                let _ = self.config.save();
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::SettingsLineHeightLarger => {
                self.config.line_height_pct = (self.config.line_height_pct + 5).min(180);
                let _ = self.config.save();
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::SettingsCursorStyle(style) => {
                self.config.cursor_style = style;
                let _ = self.config.save();
                for pane in self.workspace.panes.values() {
                    pane.apply_cursor_pref(&self.config);
                }
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::SettingsToggleBlink => {
                self.config.cursor_blink = !self.config.cursor_blink;
                let _ = self.config.save();
                for pane in self.workspace.panes.values() {
                    pane.apply_cursor_pref(&self.config);
                }
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::SettingsToggleCopyOnSelect => {
                self.config.copy_on_select = !self.config.copy_on_select;
                let _ = self.config.save();
                self.request_redraw();
            }
            HitAction::SettingsToggleSidebarDefault => {
                self.config.sidebar_visible = !self.config.sidebar_visible;
                let _ = self.config.save();
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::SettingsToggleFadeInactive => {
                self.config.fade_inactive = !self.config.fade_inactive;
                let _ = self.config.save();
                self.request_redraw();
            }
            HitAction::SettingsPanePadding(pad) => {
                self.config.pane_padding = pad;
                let _ = self.config.save();
                self.need_resize_sync = true;
                self.request_redraw();
            }
            HitAction::SettingsUpdateMode(mode) => {
                if mode == UpdateMode::Auto && !self.updater.supports_silent_auto() {
                    self.config.update_mode = UpdateMode::Prompt;
                } else {
                    self.config.update_mode = mode;
                }
                let _ = self.config.save();
                self.request_redraw();
            }
            HitAction::SettingsUpdateAction => {
                let state = self.updater.state.clone();
                match state {
                    UpdateState::Idle | UpdateState::UpToDate => {
                        let proxy = self.proxy.clone();
                        self.updater
                            .start_check(self.config.proxy.clone(), move || {
                                let _ = proxy.send_event(UserEvent::UpdaterTick);
                            });
                        self.request_redraw();
                    }
                    UpdateState::Error(_) => {
                        let proxy = self.proxy.clone();
                        if let Some(info) = self.updater.retry_available() {
                            self.updater
                                .start_download(info, self.config.proxy.clone(), move || {
                                    let _ = proxy.send_event(UserEvent::UpdaterTick);
                                });
                        } else {
                            self.updater
                                .start_check(self.config.proxy.clone(), move || {
                                    let _ = proxy.send_event(UserEvent::UpdaterTick);
                                });
                        }
                        self.request_redraw();
                    }
                    UpdateState::Available(info) => {
                        let proxy = self.proxy.clone();
                        self.updater
                            .start_download(info, self.config.proxy.clone(), move || {
                                let _ = proxy.send_event(UserEvent::UpdaterTick);
                            });
                        self.request_redraw();
                    }
                    UpdateState::ReadyToRestart(_) => {
                        self.persist_window_state();
                        crate::updater::request_relaunch();
                        event_loop.exit();
                    }
                    UpdateState::Checking | UpdateState::Downloading { .. } => {}
                }
            }
        }
    }

    /// Handles global app shortcuts before forwarding keys to IME or PTY.
    fn try_handle_shortcut(
        &mut self,
        event: &KeyEvent,
        mods: ModifiersState,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        let ctrl = mods.control_key();
        let shift = mods.shift_key();
        let alt = mods.alt_key();
        let cmd = mods.super_key();

        if self.context_menu.is_some() {
            if event.logical_key == Key::Named(NamedKey::Escape) {
                self.context_menu = None;
                self.request_redraw();
                return true;
            }
            self.context_menu = None;
        }

        if event.logical_key == Key::Character(",".into()) && (ctrl || cmd) && !alt {
            self.handle_action(HitAction::ToggleSettings, event_loop);
            return true;
        }

        if self.settings_open {
            if event.logical_key == Key::Named(NamedKey::Escape) {
                if self.font_dropdown_open {
                    self.font_dropdown_open = false;
                } else {
                    self.settings_open = false;
                }
                self.request_redraw();
                return true;
            }
            return true;
        }

        // Ctrl+Tab / Ctrl+Shift+Tab switch tabs.
        if ctrl && !alt && !cmd && event.logical_key == Key::Named(NamedKey::Tab) {
            let n = self.workspace.tabs.len();
            if n > 1 {
                let next = if shift {
                    (self.workspace.active_tab + n - 1) % n
                } else {
                    (self.workspace.active_tab + 1) % n
                };
                self.workspace.select_tab(next);
                self.need_resize_sync = true;
                self.request_redraw();
            }
            return true;
        }

        // Shift+PageUp/PageDown/Home/End scroll history outside alternate screen (ELYTerminal).
        if shift && !ctrl && !alt && !cmd {
            let in_alt = self
                .workspace
                .active_pane()
                .is_some_and(|p| p.mode().contains(TermMode::ALT_SCREEN));
            if !in_alt {
                match event.logical_key {
                    Key::Named(NamedKey::PageUp) => {
                        if let Some(p) = self.workspace.active_pane() {
                            let step = (p.rows.saturating_sub(1)).max(1) as i32;
                            p.scroll_lines(step);
                        }
                        self.request_redraw();
                        return true;
                    }
                    Key::Named(NamedKey::PageDown) => {
                        if let Some(p) = self.workspace.active_pane() {
                            let step = (p.rows.saturating_sub(1)).max(1) as i32;
                            p.scroll_lines(-step);
                        }
                        self.request_redraw();
                        return true;
                    }
                    Key::Named(NamedKey::Home) => {
                        if let Some(p) = self.workspace.active_pane() {
                            p.scroll_to_top();
                        }
                        self.request_redraw();
                        return true;
                    }
                    Key::Named(NamedKey::End) => {
                        if let Some(p) = self.workspace.active_pane() {
                            p.scroll_to_bottom();
                        }
                        self.request_redraw();
                        return true;
                    }
                    _ => {}
                }
            }
        }

        // Alt+Arrow or Ctrl+Shift+Arrow moves focus between split panes.
        if (alt && !ctrl && !cmd) || (ctrl && shift && !alt && !cmd) {
            let dir = match event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => Some(Toward::Left),
                Key::Named(NamedKey::ArrowRight) => Some(Toward::Right),
                Key::Named(NamedKey::ArrowUp) => Some(Toward::Up),
                Key::Named(NamedKey::ArrowDown) => Some(Toward::Down),
                _ => None,
            };
            if let Some(toward) = dir {
                self.workspace
                    .focus_neighbor(self.hits.workspace_area, OUTER_GAP, toward);
                self.reset_blink();
                self.request_redraw();
                return true;
            }
        }

        let linux_shortcut = ctrl && shift && !alt && !cmd;
        let mac_shortcut = cmd && !ctrl && !alt;

        if let Key::Character(raw) = &event.logical_key {
            let ch = raw.to_ascii_lowercase();
            // Font zoom: Ctrl+=/Ctrl+-/Ctrl+0 or Cmd+=/Cmd+-/Cmd+0
            if (ctrl && !alt && !shift) || mac_shortcut {
                match ch.as_str() {
                    "=" | "+" => {
                        self.adjust_font_size(1.0);
                        return true;
                    }
                    "-" => {
                        self.adjust_font_size(-1.0);
                        return true;
                    }
                    "0" => {
                        self.config.font_size = 14.0;
                        let _ = self.config.save();
                        self.need_resize_sync = true;
                        self.request_redraw();
                        return true;
                    }
                    _ => {}
                }
            }
            if linux_shortcut || (mac_shortcut && !shift) {
                match ch.as_str() {
                    "t" => {
                        self.spawn_new_tab();
                        return true;
                    }
                    "w" => {
                        if let Some(id) = self.workspace.active_pane_id() {
                            self.handle_action(HitAction::PaneClose(id), event_loop);
                        }
                        return true;
                    }
                    "d" => {
                        if let Some(id) = self.workspace.active_pane_id() {
                            self.split_pane(id, Axis::Horizontal);
                        }
                        return true;
                    }
                    "e" if linux_shortcut => {
                        if let Some(id) = self.workspace.active_pane_id() {
                            self.split_pane(id, Axis::Vertical);
                        }
                        return true;
                    }
                    "z" => {
                        if let Some(id) = self.workspace.active_pane_id() {
                            self.handle_action(HitAction::PaneZoom(id), event_loop);
                        }
                        return true;
                    }
                    "b" => {
                        self.handle_action(HitAction::ToggleSidebar, event_loop);
                        return true;
                    }
                    "c" => {
                        self.copy_selection();
                        return true;
                    }
                    "v" => {
                        self.paste_clipboard();
                        return true;
                    }
                    "k" => {
                        if let Some(id) = self.workspace.active_pane_id() {
                            self.handle_action(HitAction::PaneClear(id), event_loop);
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            // macOS Cmd+Shift+D splits down (matching Rex / Ghostty).
            if mac_shortcut && shift && ch == "d" {
                if let Some(id) = self.workspace.active_pane_id() {
                    self.split_pane(id, Axis::Vertical);
                }
                return true;
            }
            // Alt+1..9 or Cmd+1..9 jump directly to tab.
            if ((alt && !ctrl && !cmd) || (mac_shortcut && !shift))
                && let Some(digit) = ch.chars().next().and_then(|c| c.to_digit(10))
                && (1..=9).contains(&digit)
            {
                let idx = (digit - 1) as usize;
                if idx < self.workspace.tabs.len() {
                    self.workspace.select_tab(idx);
                    self.need_resize_sync = true;
                    self.request_redraw();
                    return true;
                }
            }
        }

        false
    }

    fn dispatch_terminal_key(&mut self, event: &KeyEvent, mods: ModifiersState) {
        let Some(pane) = self.workspace.active_pane() else {
            return;
        };
        let app_cursor = pane.mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = encode_key(event, mods, app_cursor) {
            pane.clear_selection();
            pane.scroll_to_bottom();
            pane.write_bytes(bytes);
            self.reset_blink();
            self.request_redraw();
        }
    }

    fn handle_ime(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, cursor) => {
                self.preedit = text;
                self.preedit_caret = cursor.map_or(self.preedit.len(), |(start, _)| start);
                self.reset_blink();
                self.request_redraw();
            }
            Ime::Commit(text) => {
                self.preedit.clear();
                self.preedit_caret = 0;
                if !text.is_empty()
                    && let Some(pane) = self.workspace.active_pane()
                {
                    pane.clear_selection();
                    pane.scroll_to_bottom();
                    pane.write_bytes(text.into_bytes());
                }
                self.reset_blink();
                self.request_redraw();
            }
            Ime::Enabled | Ime::Disabled => {}
        }
    }

    fn pointer_to_cell(&self, grid: Rect, x: f32, y: f32) -> (usize, usize, Side) {
        let cw = self.hits.cell_w.max(1.0);
        let lh = self.hits.line_h.max(1.0);
        let rel_x = (x - grid.x).max(0.0);
        let rel_y = (y - grid.y).max(0.0);
        let col = (rel_x / cw).floor() as usize;
        let row = (rel_y / lh).floor() as usize;
        let frac = (rel_x / cw) - col as f32;
        let side = if frac < 0.5 { Side::Left } else { Side::Right };
        (col, row, side)
    }

    fn render(&mut self) {
        if self.need_resize_sync {
            self.sync_pane_sizes();
        }
        let theme = self.active_theme();
        let window_maximized = self.window_maximized();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let effective_hover = if self.dragging_divider.is_some()
            || self.dragging_sidebar
            || self.dragging_scrollbar.is_some()
        {
            None
        } else {
            self.hover_pos
        };
        let state = RenderState {
            workspace: &self.workspace,
            tabs: self.hits.tabs,
            config: &self.config,
            theme,
            update_state: &self.updater.state,
            supports_silent_auto: self.updater.supports_silent_auto(),
            hover_pos: effective_hover,
            cursor_visible: self.cursor_visible,
            preedit: &self.preedit,
            preedit_caret: self.preedit_caret,
            settings_open: self.settings_open,
            settings_page: self.settings_page,
            system_dark: self.system_dark,
            mono_fonts: &self.mono_fonts,
            proxy_summary: self.proxy_summary.as_deref(),
            font_dropdown_open: self.font_dropdown_open,
            font_list_scroll: self.font_list_scroll,
            context_menu: self.context_menu.as_ref(),
            window_focused: self.window_focused,
            window_maximized,
            dragging_scrollbar: self.dragging_scrollbar.map(|s| s.pane_id),
            dragging_sidebar: self.dragging_sidebar,
        };
        let mut hits = HitMap::default();
        renderer.draw(|frame| {
            hits = draw_window(frame, &state);
        });
        let size_changed = (self.hits.workspace_area.w - hits.workspace_area.w).abs() > 0.5
            || (self.hits.workspace_area.h - hits.workspace_area.h).abs() > 0.5
            || (self.hits.cell_w - hits.cell_w).abs() > 0.01
            || (self.hits.line_h - hits.line_h).abs() > 0.01;
        self.hits = hits;
        self.need_redraw = false;

        if size_changed {
            self.sync_pane_sizes();
            self.request_redraw();
        }
        self.sync_focus_reporting();
        self.sync_ime_spot();
    }
}

impl ApplicationHandler<UserEvent> for ForgeApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        #[allow(unused_mut)]
        let mut attrs = WindowAttributes::default()
            .with_title("Forge")
            .with_decorations(false)
            .with_window_icon(load_window_icon())
            .with_inner_size(LogicalSize::new(
                f64::from(self.config.window_width),
                f64::from(self.config.window_height),
            ))
            .with_maximized(self.config.window_maximized)
            .with_min_inner_size(LogicalSize::new(480.0, 320.0));
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use winit::platform::x11::WindowAttributesExtX11;
            attrs = attrs.with_name("io.github.wheelshed.forge", "forge");
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                eprintln!("[forge] 创建窗口失败: {err}");
                event_loop.exit();
                return;
            }
        };
        window.set_ime_allowed(true);
        if let Some(os_theme) = window.theme() {
            self.system_dark = os_theme == winit::window::Theme::Dark;
        }

        let fonts = build_font_set(&self.config.font_family);
        let bg = self.active_theme().sidebar;
        let renderer = match Renderer::new(window.clone(), bg, &fonts) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("[forge] 初始化渲染器失败: {err}");
                event_loop.exit();
                return;
            }
        };

        self.window = Some(window);
        self.renderer = Some(renderer);
        self.spawn_new_tab();
        self.trigger_auto_update_check();
        self.spawn_font_scan();
        self.spawn_proxy_probe();
        self.probe_system_theme();
        self.reset_blink();
        self.request_redraw();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::PtyWake(pane_id) => {
                if let Some(p) = self.workspace.panes.get_mut(&pane_id) {
                    p.refresh_cwd();
                }
                self.request_redraw();
            }
            UserEvent::PtyTitle(pane_id, title) => {
                if let Some(p) = self.workspace.panes.get_mut(&pane_id) {
                    p.title = title;
                    p.refresh_cwd();
                }
                self.request_redraw();
            }
            UserEvent::PtyExit(pane_id) => {
                if self.workspace.close_pane(pane_id) {
                    self.persist_window_state();
                    event_loop.exit();
                    return;
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            UserEvent::PtyWrite(pane_id, text) => {
                if let Some(pane) = self.workspace.panes.get(&pane_id) {
                    pane.write_bytes(text.into_bytes());
                }
            }
            UserEvent::PtyColorRequest(pane_id, index, formatter) => {
                let theme = self.active_theme();
                let color: Color = if index == NamedColor::Foreground as usize {
                    theme.tt_fg
                } else if index == NamedColor::Background as usize {
                    theme.term_bg
                } else if index == NamedColor::Cursor as usize {
                    theme.tt_cursor
                } else if index < 256 {
                    theme.indexed_color(index as u8)
                } else {
                    theme.tt_fg
                };
                let rgb = Rgb {
                    r: (color.r * 255.0).round() as u8,
                    g: (color.g * 255.0).round() as u8,
                    b: (color.b * 255.0).round() as u8,
                };
                let reply = formatter(rgb);
                if let Some(pane) = self.workspace.panes.get(&pane_id) {
                    pane.write_bytes(reply.into_bytes());
                }
            }
            UserEvent::PtySizeRequest(pane_id, formatter) => {
                if let Some(pane) = self.workspace.panes.get(&pane_id) {
                    let ws = WindowSize {
                        num_lines: pane.rows as u16,
                        num_cols: pane.cols as u16,
                        cell_width: self.hits.cell_w.round().max(1.0) as u16,
                        cell_height: self.hits.line_h.round().max(1.0) as u16,
                    };
                    let reply = formatter(ws);
                    pane.write_bytes(reply.into_bytes());
                }
            }
            UserEvent::PtyClipboardStore(text) => {
                if let Some(cb) = self.clipboard() {
                    let _ = cb.set_text(text);
                }
            }
            UserEvent::UpdaterTick => {
                let auto_dl = self.config.update_mode == UpdateMode::Auto;
                let proxy = self.proxy.clone();
                if self.updater.poll(auto_dl, &self.config.proxy, move || {
                    let p = proxy.clone();
                    Box::new(move || {
                        let _ = p.send_event(UserEvent::UpdaterTick);
                    })
                }) {
                    self.request_redraw();
                }
            }
            UserEvent::FontsLoaded(fonts) => {
                self.mono_fonts = fonts;
                if self.settings_open && self.settings_page == SettingsPage::Terminal {
                    self.request_redraw();
                }
            }
            UserEvent::ProxyResolved(summary) => {
                self.proxy_summary = summary;
                if self.settings_open && self.settings_page == SettingsPage::General {
                    self.request_redraw();
                }
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            UserEvent::SystemTheme(dark) => {
                if self.system_dark != dark {
                    self.system_dark = dark;
                    self.sync_renderer_bg();
                    self.request_redraw();
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.persist_window_state();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize();
                }
                if let Some(w) = &self.window
                    && !w.is_maximized()
                {
                    let scale = w.scale_factor() as f32;
                    let lw = (size.width as f32 / scale).round();
                    let lh = (size.height as f32 / scale).round();
                    if lw >= 480.0 && lh >= 320.0 {
                        self.config.window_width = lw;
                        self.config.window_height = lh;
                    }
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize();
                }
                self.need_resize_sync = true;
                self.request_redraw();
            }
            WindowEvent::ThemeChanged(os_theme) => {
                let dark = os_theme == winit::window::Theme::Dark;
                if self.system_dark != dark {
                    self.system_dark = dark;
                    self.sync_renderer_bg();
                    self.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                self.ime_area_sent = None;
                self.sync_focus_reporting();
                #[cfg(all(unix, not(target_os = "macos")))]
                if let Some(w) = &self.window {
                    crate::x11::xim::focus(w, focused);
                    self.drain_xim_text(event_loop);
                }
                if focused {
                    self.trigger_auto_update_check();
                    self.probe_system_theme();
                }
                self.reset_blink();
                self.request_redraw();
            }
            WindowEvent::DroppedFile(path) => {
                if !self.settings_open
                    && let Some(pane) = self.workspace.active_pane()
                {
                    let quoted = shell_quote_path(&path);
                    pane.clear_selection();
                    pane.scroll_to_bottom();
                    pane.write_bytes(quoted.into_bytes());
                    self.reset_blink();
                    self.request_redraw();
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Ime(ime) => {
                self.handle_ime(ime);
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                #[cfg(all(unix, not(target_os = "macos")))]
                if !is_synthetic
                    && self.xim_active
                    && !self.settings_open
                    && self.context_menu.is_none()
                    && let Some(w) = &self.window
                {
                    let forwarded = crate::x11::xim::key(w, &event, self.modifiers);
                    self.drain_xim_text(event_loop);
                    if forwarded || event.state != ElementState::Pressed {
                        return;
                    }
                }
                #[cfg(any(not(unix), target_os = "macos"))]
                let _ = is_synthetic;
                if event.state != ElementState::Pressed {
                    return;
                }
                if self.try_handle_shortcut(&event, self.modifiers, event_loop) {
                    return;
                }
                self.dispatch_terminal_key(&event, self.modifiers);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self
                    .window
                    .as_ref()
                    .map_or(1.0, |w| w.scale_factor() as f32);
                let x = position.x as f32 / scale;
                let y = position.y as f32 / scale;
                self.hover_pos = Some((x, y));

                if self.dragging_sidebar {
                    self.config.sidebar_width = x.round().clamp(150.0, 360.0);
                    self.need_resize_sync = true;
                    self.request_redraw();
                    return;
                }

                if let Some(sb) = self.dragging_scrollbar {
                    self.scroll_pane_from_scrollbar(sb, y);
                    self.request_redraw();
                    return;
                }

                if let Some(div) = self.dragging_divider {
                    let share = share_from_pointer(div, x, y);
                    self.workspace.resize_divider(div.key, share);
                    self.need_resize_sync = true;
                    self.request_redraw();
                    return;
                }

                if let Some((pane_id, grid, btn)) = self.mouse_report_pane {
                    let (col, row, _) = self.pointer_to_cell(grid, x, y);
                    if self.last_mouse_cell != Some((col, row)) {
                        self.last_mouse_cell = Some((col, row));
                        self.send_mouse_to_pane(
                            pane_id,
                            grid,
                            x,
                            y,
                            Some(btn),
                            TermMouseGesture::Motion,
                        );
                    }
                    return;
                }

                if let Some((pane_id, grid)) = self.selecting_pane {
                    if y < grid.y {
                        if let Some(pane) = self.workspace.panes.get(&pane_id) {
                            pane.scroll_lines(1);
                        }
                    } else if y > grid.y + grid.h
                        && let Some(pane) = self.workspace.panes.get(&pane_id)
                    {
                        pane.scroll_lines(-1);
                    }
                    let (col, row, side) = self.pointer_to_cell(grid, x, y);
                    if let Some(pane) = self.workspace.panes.get(&pane_id) {
                        pane.update_selection(col, row, side);
                    }
                    self.request_redraw();
                    return;
                }

                if !self.settings_open
                    && self.context_menu.is_none()
                    && let Some((pane_id, grid)) = self.hits.pane_grid_at(x, y)
                    && x >= grid.x
                    && x <= grid.x + grid.w
                    && y >= grid.y
                    && y <= grid.y + grid.h
                    && let Some(pane) = self.workspace.panes.get(&pane_id)
                    && pane.mode().contains(TermMode::MOUSE_MOTION)
                    && !self.modifiers.shift_key()
                {
                    let (col, row, _) = self.pointer_to_cell(grid, x, y);
                    if self.last_mouse_cell != Some((col, row)) {
                        self.last_mouse_cell = Some((col, row));
                        self.send_mouse_to_pane(
                            pane_id,
                            grid,
                            x,
                            y,
                            None,
                            TermMouseGesture::Motion,
                        );
                    }
                }

                let resize_dir = self.edge_resize_direction(x, y);
                if let Some(w) = &self.window {
                    let icon = if let Some(dir) = resize_dir {
                        match dir {
                            ResizeDirection::North => CursorIcon::NResize,
                            ResizeDirection::South => CursorIcon::SResize,
                            ResizeDirection::East => CursorIcon::EResize,
                            ResizeDirection::West => CursorIcon::WResize,
                            ResizeDirection::NorthEast => CursorIcon::NeResize,
                            ResizeDirection::NorthWest => CursorIcon::NwResize,
                            ResizeDirection::SouthEast => CursorIcon::SeResize,
                            ResizeDirection::SouthWest => CursorIcon::SwResize,
                        }
                    } else if !self.settings_open {
                        if self.hits.hit_sidebar_resize(x, y) {
                            CursorIcon::ColResize
                        } else if self.hits.hit_scrollbar(x, y).is_some() {
                            CursorIcon::Default
                        } else if let Some(div) = self.hits.hit_divider(x, y) {
                            match div.axis {
                                Axis::Horizontal => CursorIcon::ColResize,
                                Axis::Vertical => CursorIcon::RowResize,
                            }
                        } else if let Some((pane_id, g)) = self.hits.pane_grid_at(x, y)
                            && x >= g.x
                            && x <= g.x + g.w
                            && y >= g.y
                            && y <= g.y + g.h
                        {
                            let mouse_tracked = !self.modifiers.shift_key()
                                && self
                                    .workspace
                                    .panes
                                    .get(&pane_id)
                                    .is_some_and(|p| p.mode().intersects(TermMode::MOUSE_MODE));
                            if mouse_tracked {
                                CursorIcon::Default
                            } else {
                                CursorIcon::Text
                            }
                        } else if matches!(
                            self.hits.hit_action(x, y),
                            Some(action)
                                if !matches!(
                                    action,
                                    HitAction::TitlebarDrag(_)
                                        | HitAction::SettingsNoop
                                        | HitAction::ContextDismiss
                                        | HitAction::PaneBody(_)
                                )
                        ) {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Default
                        }
                    } else {
                        CursorIcon::Default
                    };
                    w.set_cursor(icon);
                }
                self.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.hover_pos = None;
                self.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some((x, y)) = self.hover_pos else {
                    return;
                };
                if state == ElementState::Released
                    && let Some((pane_id, grid, btn)) = self.mouse_report_pane.take()
                {
                    self.last_mouse_cell = None;
                    self.send_mouse_to_pane(
                        pane_id,
                        grid,
                        x,
                        y,
                        Some(btn),
                        TermMouseGesture::Release,
                    );
                    return;
                }
                if button == MouseButton::Left {
                    match state {
                        ElementState::Pressed => {
                            if let Some(dir) = self.edge_resize_direction(x, y) {
                                if let Some(w) = &self.window {
                                    let _ = w.drag_resize_window(dir);
                                }
                                return;
                            }
                            if !self.settings_open
                                && self.context_menu.is_none()
                                && self.hits.hit_sidebar_resize(x, y)
                            {
                                let now = Instant::now();
                                if self
                                    .last_sidebar_edge_click
                                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(380))
                                {
                                    self.last_sidebar_edge_click = None;
                                    self.config.sidebar_width = Config::default().sidebar_width;
                                    let _ = self.config.save();
                                    self.need_resize_sync = true;
                                    self.request_redraw();
                                } else {
                                    self.last_sidebar_edge_click = Some(now);
                                    self.dragging_sidebar = true;
                                }
                                return;
                            }
                            if !self.settings_open
                                && self.context_menu.is_none()
                                && let Some(sb) = self.hits.hit_scrollbar(x, y)
                            {
                                self.workspace.focus_pane(sb.pane_id);
                                self.scroll_pane_from_scrollbar(sb, y);
                                self.dragging_scrollbar = Some(sb);
                                self.request_redraw();
                                return;
                            }
                            if !self.settings_open
                                && self.context_menu.is_none()
                                && let Some(div) = self.hits.hit_divider(x, y)
                            {
                                let now = Instant::now();
                                if self.last_divider_click.is_some_and(|(t, k)| {
                                    k == div.key
                                        && now.duration_since(t) < Duration::from_millis(380)
                                }) {
                                    self.last_divider_click = None;
                                    self.workspace.resize_divider(div.key, 0.5);
                                    self.need_resize_sync = true;
                                    self.request_redraw();
                                } else {
                                    self.last_divider_click = Some((now, div.key));
                                    self.dragging_divider = Some(div);
                                }
                                return;
                            }
                            if let Some(action) = self.hits.hit_action(x, y) {
                                if let HitAction::TitlebarDrag(pane_id) = action {
                                    self.context_menu = None;
                                    if let Some(id) = pane_id {
                                        self.workspace.focus_pane(id);
                                        self.reset_blink();
                                        self.request_redraw();
                                    }
                                    let now = Instant::now();
                                    let is_double = self.last_titlebar_click.is_some_and(
                                        |(t, (lx, ly))| {
                                            now.duration_since(t) < Duration::from_millis(380)
                                                && (lx - x).hypot(ly - y) < 6.0
                                        },
                                    );
                                    if is_double {
                                        self.last_titlebar_click = None;
                                        self.handle_action(
                                            HitAction::WindowToggleMaximize,
                                            event_loop,
                                        );
                                    } else {
                                        self.last_titlebar_click = Some((now, (x, y)));
                                        if let Some(w) = &self.window {
                                            let _ = w.drag_window();
                                        }
                                    }
                                    return;
                                }
                                if let HitAction::PaneBody(pane_id) = action {
                                    self.workspace.focus_pane(pane_id);
                                    if let Some((_, grid)) = self.hits.pane_grid_at(x, y)
                                        && y >= grid.y
                                    {
                                        if self.send_mouse_to_pane(
                                            pane_id,
                                            grid,
                                            x,
                                            y,
                                            Some(TermMouseButton::Left),
                                            TermMouseGesture::Press,
                                        ) {
                                            let (col, row, _) = self.pointer_to_cell(grid, x, y);
                                            self.mouse_report_pane =
                                                Some((pane_id, grid, TermMouseButton::Left));
                                            self.last_mouse_cell = Some((col, row));
                                            self.reset_blink();
                                            self.request_redraw();
                                            return;
                                        }
                                        let now = Instant::now();
                                        let clicks = match self.last_click {
                                            Some((t, (lx, ly), n))
                                                if now.duration_since(t)
                                                    < Duration::from_millis(380)
                                                    && (lx - x).hypot(ly - y) < 6.0 =>
                                            {
                                                (n % 3) + 1
                                            }
                                            _ => 1,
                                        };
                                        self.last_click = Some((now, (x, y), clicks));
                                        let kind = match clicks {
                                            2 => SelectionType::Semantic,
                                            3 => SelectionType::Lines,
                                            _ => SelectionType::Simple,
                                        };
                                        let (col, row, side) = self.pointer_to_cell(grid, x, y);
                                        if let Some(pane) = self.workspace.panes.get(&pane_id) {
                                            pane.start_selection(col, row, side, kind);
                                        }
                                        self.selecting_pane = Some((pane_id, grid));
                                    }
                                    self.reset_blink();
                                    self.request_redraw();
                                } else {
                                    self.handle_action(action, event_loop);
                                }
                            }
                        }
                        ElementState::Released => {
                            if self.dragging_sidebar {
                                self.dragging_sidebar = false;
                                let _ = self.config.save();
                                self.request_redraw();
                            }
                            if self.dragging_scrollbar.take().is_some() {
                                self.request_redraw();
                            }
                            if self.selecting_pane.is_some() && self.config.copy_on_select {
                                self.copy_selection();
                            }
                            self.dragging_divider = None;
                            self.selecting_pane = None;
                        }
                    }
                } else if button == MouseButton::Right && state == ElementState::Pressed {
                    if self.settings_open {
                        return;
                    }
                    if let Some(tab_idx) = self.hits.tab_at(x, y) {
                        self.context_menu = Some(ContextMenu {
                            x,
                            y,
                            kind: ContextMenuKind::Tab(tab_idx),
                        });
                        self.request_redraw();
                    } else if let Some((pane_id, grid)) = self.hits.pane_grid_at(x, y) {
                        self.workspace.focus_pane(pane_id);
                        if y >= grid.y
                            && self.send_mouse_to_pane(
                                pane_id,
                                grid,
                                x,
                                y,
                                Some(TermMouseButton::Right),
                                TermMouseGesture::Press,
                            )
                        {
                            let (col, row, _) = self.pointer_to_cell(grid, x, y);
                            self.mouse_report_pane =
                                Some((pane_id, grid, TermMouseButton::Right));
                            self.last_mouse_cell = Some((col, row));
                            self.request_redraw();
                            return;
                        }
                        self.context_menu = Some(ContextMenu {
                            x,
                            y,
                            kind: ContextMenuKind::Pane(pane_id),
                        });
                        self.request_redraw();
                    } else if self.context_menu.take().is_some() {
                        self.request_redraw();
                    }
                } else if button == MouseButton::Middle && state == ElementState::Pressed {
                    self.context_menu = None;
                    if !self.settings_open
                        && let Some(tab_idx) = self.hits.tab_at(x, y)
                    {
                        self.handle_action(HitAction::CloseTab(tab_idx), event_loop);
                        return;
                    }
                    if !self.settings_open
                        && let Some((pane_id, grid)) = self.hits.pane_grid_at(x, y)
                        && y >= grid.y
                        && self.send_mouse_to_pane(
                            pane_id,
                            grid,
                            x,
                            y,
                            Some(TermMouseButton::Middle),
                            TermMouseGesture::Press,
                        )
                    {
                        let (col, row, _) = self.pointer_to_cell(grid, x, y);
                        self.mouse_report_pane = Some((pane_id, grid, TermMouseButton::Middle));
                        self.last_mouse_cell = Some((col, row));
                        return;
                    }
                    self.paste_clipboard();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.settings_open {
                    if self.settings_page == SettingsPage::Terminal
                        && self.font_dropdown_open
                        && let Some((hx, hy)) = self.hover_pos
                        && self
                            .hits
                            .font_list_rect
                            .is_some_and(|r| crate::render::rect_contains(r, hx, hy))
                    {
                        let dy = match delta {
                            MouseScrollDelta::LineDelta(_, y) => -y * 30.0,
                            MouseScrollDelta::PixelDelta(pos) => -(pos.y as f32),
                        };
                        let max_scroll = self.hits.font_list_max_scroll;
                        self.font_list_scroll = (self.font_list_scroll + dy).clamp(0.0, max_scroll);
                        self.request_redraw();
                    }
                    return;
                }
                let Some((x, y)) = self.hover_pos else {
                    return;
                };
                if self.context_menu.is_some() {
                    return;
                }
                // Ctrl+Wheel (or Cmd+Wheel on macOS) zooms terminal font size (aligned with ELYTerminal).
                if (self.modifiers.control_key() || self.modifiers.super_key())
                    && !self.modifiers.alt_key()
                {
                    let dy = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
                    };
                    if dy.abs() > 0.01 {
                        self.adjust_font_size(if dy > 0.0 { 1.0 } else { -1.0 });
                    }
                    return;
                }
                if crate::render::rect_contains(self.hits.tabs.area, x, y) {
                    let (dx, dy) = match delta {
                        MouseScrollDelta::LineDelta(dx, dy) => (dx, dy),
                        MouseScrollDelta::PixelDelta(pos) => {
                            let scale = self.window.as_ref().map_or(1.0, |w| w.scale_factor());
                            let delta = pos.to_logical::<f32>(scale);
                            (delta.x / 32.0, delta.y / 32.0)
                        }
                    };
                    let steps = if dy.abs() >= dx.abs() { dy } else { dx };
                    if self.hits.tabs.scroll(-steps) {
                        self.request_redraw();
                    }
                    return;
                }
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0).round() as i32,
                    MouseScrollDelta::PixelDelta(pos) => {
                        (pos.y as f32 / self.hits.line_h.max(12.0)).round() as i32
                    }
                };
                if lines == 0 {
                    return;
                }
                if let Some((id, grid)) = self.hits.pane_grid_at(x, y)
                    && let Some(pane) = self.workspace.panes.get(&id)
                {
                    let mode = pane.mode();
                    let steps = lines.unsigned_abs().min(10);
                    if !self.modifiers.shift_key() && mode.intersects(TermMode::MOUSE_MODE) {
                        let btn = if lines > 0 {
                            TermMouseButton::WheelUp
                        } else {
                            TermMouseButton::WheelDown
                        };
                        for _ in 0..steps {
                            self.send_mouse_to_pane(
                                id,
                                grid,
                                x,
                                y,
                                Some(btn),
                                TermMouseGesture::Press,
                            );
                        }
                        return;
                    }
                    if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                        let seq = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                            (true, true) => b"\x1bOA",
                            (true, false) => b"\x1b[A",
                            (false, true) => b"\x1bOB",
                            (false, false) => b"\x1b[B",
                        };
                        let mut bytes = Vec::with_capacity(steps as usize * 3);
                        for _ in 0..steps {
                            bytes.extend_from_slice(seq);
                        }
                        pane.write_bytes(bytes);
                        return;
                    }
                    pane.scroll_lines(lines);
                    self.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.render();
                #[cfg(all(unix, not(target_os = "macos")))]
                self.drain_xim_text(event_loop);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut wake_at: Option<Instant> = None;

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if crate::x11::xim::poll() {
                self.drain_xim_text(event_loop);
            }
            if let Some(every) = crate::x11::xim::polling() {
                let next = now + every;
                wake_at = Some(wake_at.map_or(next, |w| w.min(next)));
            }
        }

        if self.config.cursor_blink
            && self.window_focused
            && let Some(deadline) = self.next_blink
        {
            if now >= deadline {
                self.cursor_visible = !self.cursor_visible;
                self.next_blink = Some(now + BLINK_INTERVAL);
                self.request_redraw();
            }
            if let Some(next) = self.next_blink {
                wake_at = Some(wake_at.map_or(next, |w| w.min(next)));
            }
        }

        match wake_at {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}
