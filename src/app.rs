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
use winit::window::{CursorIcon, Icon as WindowIcon, Window, WindowAttributes, WindowId};

use crate::config::{Config, UpdateMode};
use crate::fonts::build_font_set;
use crate::install::detect_install_kind;
use crate::keys::{encode_key, encode_paste};
use crate::panes::{Axis, DividerHit, PaneId, Toward};
use crate::pty::{SpawnGrid, UserEvent};
use crate::render::{
    ContextMenu, ContextMenuKind, HitAction, HitMap, OUTER_GAP, RenderState, SettingsPage,
    draw_window, grid_dimensions, share_from_pointer,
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
    selecting_pane: Option<(PaneId, Rect)>,
    last_click: Option<(Instant, (f32, f32), u8)>,
    preedit: String,
    preedit_caret: usize,
    settings_open: bool,
    settings_page: SettingsPage,
    system_dark: bool,
    mono_fonts: Vec<String>,
    font_list_scroll: f32,
    context_menu: Option<ContextMenu>,
    window_focused: bool,
    cursor_visible: bool,
    next_blink: Option<Instant>,
    need_redraw: bool,
    need_resize_sync: bool,
    clipboard: Option<arboard::Clipboard>,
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
            selecting_pane: None,
            last_click: None,
            preedit: String::new(),
            preedit_caret: 0,
            settings_open: false,
            settings_page: SettingsPage::General,
            system_dark: true,
            mono_fonts: Vec::new(),
            font_list_scroll: 0.0,
            context_menu: None,
            window_focused: true,
            cursor_visible: true,
            next_blink: None,
            need_redraw: true,
            need_resize_sync: true,
            clipboard: None,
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

    fn sync_ime_spot(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let Some(cursor_rect) = self.hits.active_cursor_rect else {
            return;
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.xim_active = crate::x11::xim::sync_spot(window, &self.proxy, cursor_rect);
            if self.xim_active {
                return;
            }
        }
        window.set_ime_allowed(!self.settings_open);
        window.set_ime_cursor_area(
            LogicalPosition::new(cursor_rect.x as f64, cursor_rect.y as f64),
            LogicalSize::new(cursor_rect.w.max(2.0) as f64, cursor_rect.h.max(16.0) as f64),
        );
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

    fn handle_action(&mut self, action: HitAction, event_loop: &ActiveEventLoop) {
        self.context_menu = None;
        match action {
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
                    event_loop.exit();
                    return;
                }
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
            HitAction::ToggleTheme => {
                let next = self.config.theme.toggle_visual(self.system_dark);
                self.set_appearance(next);
            }
            HitAction::ToggleSettings => {
                self.settings_open = !self.settings_open;
                if self.settings_open {
                    self.trigger_auto_update_check();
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
            HitAction::PaneClear(id) => {
                self.workspace.clear_pane(id);
                self.request_redraw();
            }
            HitAction::ContextDismiss => {
                self.request_redraw();
            }
            HitAction::SettingsClose => {
                self.settings_open = false;
                self.request_redraw();
            }
            HitAction::SettingsNoop => {}
            HitAction::SettingsNav(page) => {
                self.settings_page = page;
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
            HitAction::SettingsFontFamily(idx) => {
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
                self.reset_blink();
                self.request_redraw();
            }
            HitAction::SettingsToggleBlink => {
                self.config.cursor_blink = !self.config.cursor_blink;
                let _ = self.config.save();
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
                    UpdateState::Idle | UpdateState::UpToDate | UpdateState::Error(_) => {
                        let proxy = self.proxy.clone();
                        self.updater
                            .start_check(self.config.proxy.clone(), move || {
                                let _ = proxy.send_event(UserEvent::UpdaterTick);
                            });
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
                        crate::updater::request_relaunch();
                        event_loop.exit();
                    }
                    UpdateState::Checking | UpdateState::Downloading(_) => {}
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
                self.settings_open = false;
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

        // Shift+PageUp / Shift+PageDown scroll history.
        if shift && !ctrl && !alt && !cmd {
            match event.logical_key {
                Key::Named(NamedKey::PageUp) => {
                    if let Some(p) = self.workspace.active_pane() {
                        let step = (p.rows / 2).max(1) as i32;
                        p.scroll_lines(step);
                    }
                    self.request_redraw();
                    return true;
                }
                Key::Named(NamedKey::PageDown) => {
                    if let Some(p) = self.workspace.active_pane() {
                        let step = (p.rows / 2).max(1) as i32;
                        p.scroll_lines(-step);
                    }
                    self.request_redraw();
                    return true;
                }
                _ => {}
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
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let state = RenderState {
            workspace: &self.workspace,
            tabs: self.hits.tabs,
            config: &self.config,
            theme,
            update_state: &self.updater.state,
            supports_silent_auto: self.updater.supports_silent_auto(),
            hover_pos: self.hover_pos,
            cursor_visible: self.cursor_visible,
            preedit: &self.preedit,
            preedit_caret: self.preedit_caret,
            settings_open: self.settings_open,
            settings_page: self.settings_page,
            system_dark: self.system_dark,
            mono_fonts: &self.mono_fonts,
            font_list_scroll: self.font_list_scroll,
            context_menu: self.context_menu.as_ref(),
            window_focused: self.window_focused,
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
            .with_window_icon(load_window_icon())
            .with_inner_size(LogicalSize::new(1120.0, 740.0))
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
            #[cfg(all(unix, not(target_os = "macos")))]
            UserEvent::SystemTheme(dark) => {
                if self.system_dark != dark {
                    self.system_dark = dark;
                    self.sync_renderer_bg();
                    self.request_redraw();
                }
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            UserEvent::XimWake => {
                for ev in crate::x11::xim::drain_events() {
                    match ev {
                        crate::x11::xim::XimEvent::Ime(ime) => self.handle_ime(ime),
                        crate::x11::xim::XimEvent::Key(ke, mods) => {
                            self.dispatch_terminal_key(&ke, mods);
                        }
                    }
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
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_size) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize();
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
                #[cfg(all(unix, not(target_os = "macos")))]
                if let Some(w) = &self.window {
                    crate::x11::xim::set_focus(w, focused);
                }
                if focused {
                    self.trigger_auto_update_check();
                    self.probe_system_theme();
                }
                self.reset_blink();
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::Ime(ime) => {
                self.handle_ime(ime);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if self.try_handle_shortcut(&event, self.modifiers, event_loop) {
                    #[cfg(all(unix, not(target_os = "macos")))]
                    if self.xim_active
                        && let Some(w) = &self.window
                    {
                        crate::x11::xim::discard_key(w);
                    }
                    return;
                }
                #[cfg(all(unix, not(target_os = "macos")))]
                if self.xim_active
                    && let Some(w) = &self.window
                    && crate::x11::xim::forward_key(w, &event, self.modifiers)
                {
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

                if let Some(div) = self.dragging_divider {
                    let share = share_from_pointer(div, x, y);
                    self.workspace.resize_divider(div.key, share);
                    self.need_resize_sync = true;
                    self.request_redraw();
                    return;
                }

                if let Some((pane_id, grid)) = self.selecting_pane {
                    let (col, row, side) = self.pointer_to_cell(grid, x, y);
                    if let Some(pane) = self.workspace.panes.get(&pane_id) {
                        pane.update_selection(col, row, side);
                    }
                    self.request_redraw();
                    return;
                }

                if let Some(w) = &self.window {
                    let icon = if !self.settings_open {
                        if let Some(div) = self.hits.hit_divider(x, y) {
                            match div.axis {
                                Axis::Horizontal => CursorIcon::ColResize,
                                Axis::Vertical => CursorIcon::RowResize,
                            }
                        } else if self.hits.pane_grid_at(x, y).is_some_and(|(_, g)| {
                            x >= g.x && x <= g.x + g.w && y >= g.y && y <= g.y + g.h
                        }) {
                            CursorIcon::Text
                        } else if self.hits.hit_action(x, y).is_some() {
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
                if button == MouseButton::Left {
                    match state {
                        ElementState::Pressed => {
                            if !self.settings_open
                                && self.context_menu.is_none()
                                && let Some(div) = self.hits.hit_divider(x, y)
                            {
                                self.dragging_divider = Some(div);
                                return;
                            }
                            if let Some(action) = self.hits.hit_action(x, y) {
                                if let HitAction::PaneBody(pane_id) = action {
                                    self.workspace.focus_pane(pane_id);
                                    if let Some((_, grid)) = self.hits.pane_grid_at(x, y)
                                        && y >= grid.y
                                    {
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
                    } else if let Some((pane_id, _)) = self.hits.pane_grid_at(x, y) {
                        self.workspace.focus_pane(pane_id);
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
                    self.paste_clipboard();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.settings_open {
                    if self.settings_page == SettingsPage::Terminal
                        && let Some((hx, hy)) = self.hover_pos
                        && self
                            .hits
                            .font_list_rect
                            .is_some_and(|r| crate::render::rect_contains(r, hx, hy))
                    {
                        let dy = match delta {
                            MouseScrollDelta::LineDelta(_, y) => -y * 31.0,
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
                if let Some((id, _)) = self.hits.pane_grid_at(x, y)
                    && let Some(pane) = self.workspace.panes.get(&id)
                {
                    pane.scroll_lines(lines);
                    self.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.render();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.config.cursor_blink
            && self.window_focused
            && let Some(deadline) = self.next_blink
        {
            let now = Instant::now();
            if now >= deadline {
                self.cursor_visible = !self.cursor_visible;
                self.next_blink = Some(now + BLINK_INTERVAL);
                self.request_redraw();
            }
            if let Some(next) = self.next_blink {
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
                return;
            }
        }
        event_loop.set_control_flow(ControlFlow::Wait);
    }
}
