//! Rex & `huacnlee/nex`-grounded pure-CPU UI and terminal grid renderer on `cpui-render 0.4.3`.
//!
//! Pixel-exact visual references:
//! - User's live Rex screenshots (`merino-dark`, single-line capsule sidebar tabs, green `>_`
//!   terminal badges, borderless pane headers, 2-column Settings with theme tiles, context menu)
//! - `huacnlee/nex` (`src/ui/tokens.ts`, `src/workspace/Sidebar.tsx`, `src/workspace/Panes.tsx`,
//!   `src/workspace/Toolbar.tsx`, `src/settings/SettingsWindow.tsx`, `src/settings/ThemesPage.tsx`)

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::Flags as CellFlags;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor};
use cpui_render::{
    CellSpan, Color, Font, FontWeight, Frame, LineCap, LineJoin, Path, Rect, StrokeStyle,
};

use crate::config::{Config, CursorStylePref, PanePadding, UpdateMode};
use crate::panes::{Axis, DividerHit, PaneId};
use crate::pty::PtyPane;
use crate::theme::{
    ALPINE_MILK, BASALT_SHORE, DARK_THEMES, LIGHT_THEMES, Theme, ThemeMode, rgb, rgba,
};
use crate::updater::{CURRENT_VERSION, DownloadStage, UpdateState};
use crate::workspace::Workspace;

/// `huacnlee/nex` `tokens.ts`: `paneInset = 8`, `radius.pane = 8`, `paneHeader = 32`.
pub const OUTER_GAP: f32 = 8.0;
pub const CARD_RADIUS: f32 = 8.0;
pub const PANE_HEADER_H: f32 = 32.0;
pub const TOP_BAR_H: f32 = 40.0;

/// Fixed 4-tier UI typography scale (`huacnlee/nex` `src/ui/tokens.ts`).
/// No ad-hoc fractional font sizes anywhere in UI chrome.
const TYPE_CAPTION: f32 = 11.0; // footnotes, subtitles, tile captions, group headers, scroll badge
const TYPE_LABEL: f32 = 12.0; // section headings, buttons, segmented controls, mono keycaps/paths
const TYPE_BODY: f32 = 13.0; // form row labels, sidebar tabs, nav items, pane titles, menu items
const TYPE_TITLE: f32 = 15.0; // settings page heading, theme preview `Aa`

/// Unified Settings form rhythm aligned with Winc (`SETTINGS_CONTROL_H = 28`) & Flint (`card_row = 44`).
const FORM_ROW_H: f32 = 44.0;
const SETTINGS_CTRL_H: f32 = 28.0;

/// Optical vertical baseline inside `rect`, directly adapted from `Winc`
/// (`crates/winc-app/src/view.rs`: `optical_center` + `ui_baseline`) and `CPUI`
/// (`cpui/src/paint.rs`: physical-pixel `round_half_up`).
///
/// Using `(ascent - descent) / 2` pushes text 1.5–2px too low on Linux UI fonts
/// (`Noto Sans CJK` / `Source Han Sans` / `DejaVu Sans`) whose ascender includes large diacritic
/// headroom; centering on `(x_height + cap_height) / 4` aligns CJK and Latin ink directly with
/// geometrically centered icons, pills, toggles, and buttons across both macOS and Linux.
fn text_baseline_in(frame: &Frame<'_>, font: Font, rect: Rect) -> f32 {
    let m = frame.metrics(font);
    let optical = optical_center_from_metrics(m.x_height, m.cap_height, m.ascent, m.descent);
    let scale = frame.scale();
    ((rect.y + rect.h * 0.5 + optical) * scale + 0.5).floor() / scale
}

fn optical_center_from_metrics(x_height: f32, cap_height: f32, ascent: f32, descent: f32) -> f32 {
    if x_height > 0.0 && cap_height > 0.0 {
        (x_height + cap_height) * 0.25
    } else if cap_height > 0.0 {
        cap_height * 0.5
    } else {
        (ascent - descent) * 0.5
    }
}

/// Box-sizing `border-box` rounded stroke: insets by half stroke width and expands clip by 1px
/// so straight edges and rounded corners always render at full, uniform `width` without clipping.
fn stroke_rounded_clean(frame: &mut Frame<'_>, rect: Rect, radius: f32, width: f32, color: Color) {
    let half = width * 0.5;
    let inset = Rect::new(
        rect.x + half,
        rect.y + half,
        (rect.w - width).max(0.0),
        (rect.h - width).max(0.0),
    );
    let clip = Rect::new(rect.x - 1.0, rect.y - 1.0, rect.w + 2.0, rect.h + 2.0);
    frame.stroke_rounded(
        inset,
        (radius - half).max(0.0),
        StrokeStyle::new(width),
        color,
        clip,
    );
}

/// Multi-layer concentric elevation shadow (pure CPU, no blur cost, eliminates hard single-rect ledges).
fn draw_soft_shadow(frame: &mut Frame<'_>, rect: Rect, radius: f32, is_dark: bool, modal: bool) {
    let layers: &[(f32, f32, u8)] = match (is_dark, modal) {
        (true, true) => &[
            (1.0, 2.0, 42),
            (3.0, 5.0, 28),
            (6.0, 9.0, 18),
            (10.0, 14.0, 10),
        ],
        (false, true) => &[
            (0.5, 1.5, 16),
            (2.0, 4.0, 11),
            (5.0, 8.0, 7),
            (9.0, 13.0, 4),
        ],
        (true, false) => &[
            (0.5, 1.5, 36),
            (2.0, 3.5, 22),
            (4.5, 6.5, 12),
            (7.5, 10.0, 6),
        ],
        (false, false) => &[(0.5, 1.0, 14), (1.5, 3.0, 9), (3.5, 5.5, 5), (6.0, 8.5, 3)],
    };
    for &(spread, dy, alpha) in layers.iter().rev() {
        frame.rounded(
            Rect::new(
                rect.x - spread,
                rect.y + dy - spread * 0.4,
                rect.w + spread * 2.0,
                rect.h + spread * 1.4,
            ),
            radius + spread,
            rgba(0, 0, 0, alpha),
        );
    }
}

fn settings_card_bg(t: &Theme) -> Color {
    if t.is_dark { t.raised } else { t.bg }
}

/// CPUI control surface fill (`t.surface` in Flint): raised control fill for outline buttons,
/// steppers, and the active sliding card inside segmented controls.
fn control_surface(t: &Theme) -> Color {
    if t.is_dark {
        t.raised.mix(rgb(255, 255, 255), 0.045)
    } else {
        rgb(255, 255, 255)
    }
}

/// CPUI recessed track fill (`t.muted` in Flint) for segmented controls.
fn control_track(t: &Theme) -> Color {
    if t.is_dark {
        t.bg
    } else {
        t.bg.mix(rgb(0, 0, 0), 0.05)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Themes,
    Terminal,
}

#[derive(Debug, Clone)]
pub enum ContextMenuKind {
    Tab(usize),
    Pane(PaneId),
}

#[derive(Debug, Clone)]
pub struct ContextMenu {
    pub x: f32,
    pub y: f32,
    pub kind: ContextMenuKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitAction {
    TitlebarDrag(Option<PaneId>),
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    ToggleSidebar,
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    CloseOtherTabs(usize),
    MoveTabUp(usize),
    MoveTabDown(usize),
    ToggleSettings,
    PaneBody(PaneId),
    PaneSplitRight(PaneId),
    PaneSplitDown(PaneId),
    PaneZoom(PaneId),
    PaneClose(PaneId),
    PaneCopy(PaneId),
    PanePaste(PaneId),
    PaneSelectAll(PaneId),
    PaneClear(PaneId),
    PaneReset(PaneId),
    ScrollToBottom(PaneId),
    ContextDismiss,
    SettingsClose,
    SettingsNoop,
    SettingsNav(SettingsPage),
    SettingsAppearance(ThemeMode),
    SettingsLightTheme(&'static str),
    SettingsDarkTheme(&'static str),
    SettingsFontDropdownToggle,
    SettingsFontDropdownClose,
    SettingsFontFamily(Option<usize>),
    SettingsFontSmaller,
    SettingsFontLarger,
    SettingsLineHeightSmaller,
    SettingsLineHeightLarger,
    SettingsCursorStyle(CursorStylePref),
    SettingsToggleBlink,
    SettingsToggleCopyOnSelect,
    SettingsToggleSidebarDefault,
    SettingsToggleFadeInactive,
    SettingsPanePadding(PanePadding),
    SettingsUpdateMode(UpdateMode),
    SettingsUpdateAction,
}

#[derive(Debug, Clone, Copy)]
pub struct ScrollbarHit {
    pub pane_id: PaneId,
    pub track: Rect,
    pub thumb_h: f32,
    pub history: usize,
}

#[derive(Debug, Default)]
pub struct HitMap {
    pub items: Vec<(Rect, HitAction)>,
    pub tabs: TabScroll,
    pub tab_rows: Vec<(usize, Rect)>,
    pub panes: Vec<(PaneId, Rect, Rect)>, // (id, card_rect, grid_rect)
    pub scrollbars: Vec<ScrollbarHit>,
    pub sidebar_resize: Option<Rect>,
    pub dividers: Vec<DividerHit>,
    pub workspace_area: Rect,
    pub font_list_rect: Option<Rect>,
    pub font_list_max_scroll: f32,
    pub active_cursor_rect: Option<Rect>,
    pub cell_w: f32,
    pub line_h: f32,
}

/// Paged tab strip state shared between sidebar and collapsed topbar.
/// Only an active-tab or geometry change auto-reveals the active tab after manual scrolling.
#[derive(Debug, Default, Clone, Copy)]
pub struct TabScroll {
    first: f32,
    active: usize,
    capacity: usize,
    count: usize,
    pub area: Rect,
}

impl TabScroll {
    fn visible(
        &mut self,
        area: Rect,
        capacity: usize,
        count: usize,
        active: usize,
    ) -> std::ops::Range<usize> {
        let capacity = capacity.max(1);
        if self.active != active
            || self.capacity != capacity
            || self.count != count
            || self.area != area
        {
            self.first = self
                .first
                .clamp((active + 1).saturating_sub(capacity) as f32, active as f32);
        }
        self.area = area;
        self.capacity = capacity;
        self.active = active;
        self.count = count;
        self.scroll(0.0);
        let start = self.first.round() as usize;
        start..(start + capacity).min(count)
    }

    pub fn scroll(&mut self, delta: f32) -> bool {
        let old = self.first.round();
        self.first =
            (self.first + delta).clamp(0.0, self.count.saturating_sub(self.capacity) as f32);
        old != self.first.round()
    }
}

impl HitMap {
    pub fn hit_action(&self, x: f32, y: f32) -> Option<HitAction> {
        for &(rect, action) in self.items.iter().rev() {
            if rect_contains(rect, x, y) {
                return Some(action);
            }
        }
        None
    }

    pub fn hit_divider(&self, x: f32, y: f32) -> Option<DividerHit> {
        self.dividers
            .iter()
            .copied()
            .find(|d| rect_contains(d.hit, x, y))
    }

    pub fn tab_at(&self, x: f32, y: f32) -> Option<usize> {
        self.tab_rows
            .iter()
            .find(|(_, r)| rect_contains(*r, x, y))
            .map(|&(idx, _)| idx)
    }

    pub fn pane_grid_at(&self, x: f32, y: f32) -> Option<(PaneId, Rect)> {
        self.panes
            .iter()
            .find(|(_, card, _)| rect_contains(*card, x, y))
            .map(|&(id, _, grid)| (id, grid))
    }

    pub fn hit_scrollbar(&self, x: f32, y: f32) -> Option<ScrollbarHit> {
        self.scrollbars
            .iter()
            .copied()
            .find(|sb| rect_contains(sb.track, x, y))
    }

    pub fn hit_sidebar_resize(&self, x: f32, y: f32) -> bool {
        self.sidebar_resize.is_some_and(|r| rect_contains(r, x, y))
    }
}

pub fn rect_contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

pub struct RenderState<'a> {
    pub workspace: &'a Workspace,
    pub tabs: TabScroll,
    pub config: &'a Config,
    pub theme: &'a Theme,
    pub update_state: &'a UpdateState,
    pub supports_silent_auto: bool,
    pub hover_pos: Option<(f32, f32)>,
    pub cursor_visible: bool,
    pub preedit: &'a str,
    pub preedit_caret: usize,
    pub settings_open: bool,
    pub settings_page: SettingsPage,
    pub system_dark: bool,
    pub mono_fonts: &'a [String],
    pub proxy_summary: Option<&'a str>,
    pub font_dropdown_open: bool,
    pub font_list_scroll: f32,
    pub context_menu: Option<&'a ContextMenu>,
    pub window_focused: bool,
    pub window_maximized: bool,
    pub dragging_scrollbar: Option<PaneId>,
    pub dragging_sidebar: bool,
}

pub fn compute_cell_metrics(
    frame: &Frame<'_>,
    font_size: f32,
    line_height_pct: u16,
) -> (f32, f32, f32) {
    let m = frame.metrics(Font::mono(font_size));
    let cell_w = m.on_pixel_grid(frame.scale()).cell.max(6.0);
    let base_h = m.ascent + m.descent;
    let line_h = (base_h * (f32::from(line_height_pct) / 100.0))
        .ceil()
        .max((base_h * 0.85).ceil());
    let extra = (line_h - base_h).max(0.0);
    let baseline_off = (m.ascent + extra * 0.5).ceil();
    (cell_w, line_h, baseline_off)
}

pub fn draw_window(frame: &mut Frame<'_>, state: &RenderState<'_>) -> HitMap {
    let bounds = frame.bounds();
    let t = state.theme;
    let mut hits = HitMap {
        tabs: state.tabs,
        ..HitMap::default()
    };

    let (cell_w, line_h, baseline_off) =
        compute_cell_metrics(frame, state.config.font_size, state.config.line_height_pct);
    hits.cell_w = cell_w;
    hits.line_h = line_h;

    // Unified chrome ground (sidebar + outer pane gutter share one seamless surface).
    frame.rect(bounds, t.sidebar);

    let sidebar_w = if state.config.sidebar_visible {
        state.config.sidebar_width
    } else {
        0.0
    };

    if state.config.sidebar_visible {
        let sidebar_rect = Rect::new(0.0, 0.0, sidebar_w, bounds.h);
        draw_sidebar(frame, state, sidebar_rect, &mut hits);
        let resize_r = Rect::new(sidebar_w - 3.0, 0.0, 6.0, bounds.h);
        hits.sidebar_resize = Some(resize_r);
        if state.dragging_sidebar || is_hovered(state.hover_pos, resize_r) {
            frame.rect(
                Rect::new(
                    sidebar_w - 0.5,
                    OUTER_GAP,
                    1.0,
                    (bounds.h - OUTER_GAP * 2.0).max(0.0),
                ),
                t.border_strong,
            );
        }
    } else {
        let top_rect = Rect::new(0.0, 0.0, bounds.w, TOP_BAR_H);
        hits.items.push((top_rect, HitAction::TitlebarDrag(None)));
        draw_collapsed_topbar(frame, state, top_rect, &mut hits);
    }

    // Aligned with `huacnlee/nex` (`App.tsx` + `Panes.tsx`):
    // - With sidebar open: panes start directly at the window top (`OUTER_GAP = 8px`),
    //   zero wasted titlebar strip above the terminal.
    // - With sidebar collapsed: panes sit directly below the horizontal tab bar (`TOP_BAR_H`).
    let ws_x = if state.config.sidebar_visible {
        sidebar_w
    } else {
        OUTER_GAP
    };
    let ws_y = if state.config.sidebar_visible {
        OUTER_GAP
    } else {
        TOP_BAR_H
    };
    let ws_w = (bounds.w - ws_x - OUTER_GAP).max(40.0);
    let ws_h = (bounds.h - ws_y - OUTER_GAP).max(40.0);
    let ws_area = Rect::new(ws_x, ws_y, ws_w, ws_h);
    hits.workspace_area = ws_area;

    if let Some(tab) = state.workspace.active_tab() {
        let (pane_rects, dividers) = if let Some(zoom_id) = tab.zoomed {
            (vec![(zoom_id, ws_area)], Vec::new())
        } else {
            tab.layout.layout(ws_area, OUTER_GAP)
        };
        hits.dividers = dividers;

        let multi_pane = tab.pane_count() > 1;
        for (pane_id, card_rect) in pane_rects {
            let is_active = pane_id == tab.active_pane;
            let is_zoomed = tab.zoomed == Some(pane_id);
            let is_top_row = is_zoomed || (card_rect.y - ws_area.y).abs() < 1.5;
            let is_top_right = is_zoomed
                || (is_top_row
                    && ((card_rect.x + card_rect.w) - (ws_area.x + ws_area.w)).abs() < 1.5);
            let pane_titlebar = state.config.sidebar_visible && is_top_row;
            let pane_win_controls = state.config.sidebar_visible && is_top_right;
            let dim_inactive =
                state.config.fade_inactive && multi_pane && tab.zoomed.is_none() && !is_active;
            if let Some(pane) = state.workspace.panes.get(&pane_id) {
                let (grid_rect, cursor_rect) = draw_pane_card(
                    frame,
                    state,
                    pane,
                    card_rect,
                    is_active,
                    dim_inactive,
                    is_zoomed,
                    multi_pane,
                    pane_titlebar,
                    pane_win_controls,
                    cell_w,
                    line_h,
                    baseline_off,
                    &mut hits,
                );
                hits.panes.push((pane_id, card_rect, grid_rect));
                if is_active {
                    hits.active_cursor_rect = cursor_rect;
                }
            }
        }
    }

    if state.settings_open {
        draw_settings_modal(frame, state, bounds, &mut hits);
    }

    if let Some(menu) = state.context_menu {
        draw_context_menu(frame, state, menu, bounds, &mut hits);
    }

    hits
}

/// Self-drawn frameless window controls (`−` minimize, `□` maximize/restore, `×` close).
/// Returns the left x-coordinate of the control group so adjacent buttons stay cleanly separated.
fn draw_window_controls(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    bar: Rect,
    right_pad: f32,
    hits: &mut HitMap,
) -> f32 {
    let t = state.theme;
    let btn_w = 28.0;
    let btn_h = 24.0;
    let gap = 2.0;
    let by = bar.y + ((bar.h - btn_h) * 0.5).round();
    let close_r = Rect::new(bar.x + bar.w - right_pad - btn_w, by, btn_w, btn_h);
    let max_r = Rect::new(close_r.x - gap - btn_w, by, btn_w, btn_h);
    let min_r = Rect::new(max_r.x - gap - btn_w, by, btn_w, btn_h);

    let max_icon = if state.window_maximized {
        Icon::WindowRestore
    } else {
        Icon::WindowMaximize
    };
    draw_icon_button(
        frame,
        state,
        min_r,
        Icon::WindowMinimize,
        false,
        hits,
        HitAction::WindowMinimize,
    );
    draw_icon_button(
        frame,
        state,
        max_r,
        max_icon,
        false,
        hits,
        HitAction::WindowToggleMaximize,
    );

    let close_hovered = is_hovered(state.hover_pos, close_r);
    if close_hovered {
        frame.rounded(close_r, 6.0, t.danger);
    }
    let close_col = if close_hovered {
        rgb(255, 255, 255)
    } else {
        t.text_secondary
    };
    draw_icon(frame, Icon::Close, close_r, close_col);
    hits.items.push((close_r, HitAction::WindowClose));
    min_r.x
}

/// Left vertical sidebar (`nex/src/workspace/Sidebar.tsx`):
/// - Top `40px` bar drags the window and holds `[Sidebar]` + `[+]`.
/// - Tab rows (`30px`, `r=6` Winc/CPUI selected tint) show smart folder/program titles.
/// - Bottom `⚙ 设置` row aligns flush with the bottom of the terminal card (`8px` inset).
fn draw_sidebar(frame: &mut Frame<'_>, state: &RenderState<'_>, rect: Rect, hits: &mut HitMap) {
    let t = state.theme;

    // Top row aligned with the top pane card's 32px header (`y = OUTER_GAP..OUTER_GAP+PANE_HEADER_H`,
    // optical centerline `y = 24`) so sidebar controls, pane titles, and window buttons share one axis.
    let top_h = OUTER_GAP + PANE_HEADER_H;
    hits.items.push((
        Rect::new(rect.x, rect.y, rect.w, top_h),
        HitAction::TitlebarDrag(None),
    ));
    let btn_y = rect.y + OUTER_GAP + ((PANE_HEADER_H - 26.0) * 0.5).round();
    let toggle_btn = Rect::new(rect.x + 8.0, btn_y, 26.0, 26.0);
    let new_btn = Rect::new(rect.x + rect.w - 34.0, btn_y, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        toggle_btn,
        Icon::Sidebar,
        false,
        hits,
        HitAction::ToggleSidebar,
    );
    draw_icon_button(
        frame,
        state,
        new_btn,
        Icon::Plus,
        false,
        hits,
        HitAction::NewTab,
    );

    // Subtle Flint-style Chinese section header aligned with tab rows below.
    let session_y = rect.y + top_h + 2.0;
    let sec_font = Font::ui(TYPE_CAPTION).weight(FontWeight::MEDIUM);
    let host_row = Rect::new(rect.x + 14.0, session_y, rect.w - 28.0, 18.0);
    frame.text(
        sec_font,
        (host_row.x, text_baseline_in(frame, sec_font, host_row)),
        "会话",
        t.text_tertiary,
        rect,
    );

    let footer_h = 44.0;
    let list_top = session_y + 22.0;
    let list_clip = Rect::new(
        rect.x,
        list_top,
        rect.w,
        (rect.h - list_top - footer_h).max(0.0),
    );
    let capacity = ((list_clip.h + 2.0) / 32.0) as usize;
    let range = hits.tabs.visible(
        list_clip,
        capacity,
        state.workspace.tabs.len(),
        state.workspace.active_tab,
    );
    let ui_13 = Font::ui(TYPE_BODY);

    frame.within(list_clip, |frame| {
        for (slot, idx) in range.enumerate() {
            let tab = &state.workspace.tabs[idx];
            let y = list_top + slot as f32 * 32.0;
            let row = Rect::new(rect.x + 8.0, y, rect.w - 16.0, 30.0);
            let active = idx == state.workspace.active_tab;
            let hovered = is_hovered(state.hover_pos, row);

            if active {
                draw_selected_pill(frame, row, t, list_clip);
            } else if hovered {
                frame.rounded(row, 6.0, t.hover);
            }

            // Crisp `>_` glyph aligned with the pane header (clean in both light & dark themes).
            let icon_r = Rect::new(row.x + 7.0, row.y + 7.0, 16.0, 16.0);
            let icon_col = if active {
                t.accent
            } else if hovered {
                t.text
            } else {
                t.text_secondary
            };
            draw_icon(frame, Icon::Terminal, icon_r, icon_col);

            let (title, cwd) = state.workspace.tab_header(tab);
            let show_close = hovered && state.workspace.tabs.len() > 1;
            let text_left = row.x + 28.0;
            let text_right = if show_close {
                row.x + row.w - 26.0
            } else {
                row.x + row.w - 10.0
            };
            let text_clip = Rect::new(text_left, row.y, (text_right - text_left).max(10.0), row.h);

            // Single-line `TitleLabel` (`main` + 6px gap + muted `detail` cwd).
            let title_font = if active {
                ui_13.weight(FontWeight::MEDIUM)
            } else {
                ui_13
            };
            let title_col = if active || hovered {
                t.text
            } else {
                t.text_secondary
            };
            let baseline = text_baseline_in(frame, title_font, row);
            frame.text(
                title_font,
                (text_left, baseline),
                &title,
                title_col,
                text_clip,
            );
            let tw = frame.measure(title_font, &title);
            let cwd_x = text_left + tw + 6.0;
            if !cwd.is_empty() && cwd_x + 12.0 < text_right {
                let avail = text_right - cwd_x;
                let fitted = truncate_to_width(frame, ui_13, &cwd, avail);
                let cwd_col = if active {
                    t.text_secondary
                } else {
                    t.text_tertiary
                };
                frame.text(ui_13, (cwd_x, baseline), &fitted, cwd_col, text_clip);
            }

            hits.tab_rows.push((idx, row));
            hits.items.push((row, HitAction::SelectTab(idx)));

            if show_close {
                let close_r = Rect::new(row.x + row.w - 24.0, row.y + 5.0, 20.0, 20.0);
                draw_icon_button(
                    frame,
                    state,
                    close_r,
                    Icon::Close,
                    false,
                    hits,
                    HitAction::CloseTab(idx),
                );
            }
        }
    });

    // Bottom row mirrors top row symmetry: gear icon pinned far-left (`x = 8`), interactive
    // update button pinned far-right (`right = rect.w - 8`, flush with top-right `+` button)
    // ONLY when an update is available, downloading, ready to restart, or failed.
    let gear_btn = Rect::new(rect.x + 8.0, rect.y + rect.h - OUTER_GAP - 26.0, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        gear_btn,
        Icon::Gear,
        state.settings_open,
        hits,
        HitAction::ToggleSettings,
    );

    let max_update_w = (rect.w - 48.0).max(0.0);
    if max_update_w >= 54.0 {
        draw_update_button(
            frame,
            state,
            rect.x + rect.w - 8.0,
            gear_btn.y,
            max_update_w,
            hits,
        );
    }
}

/// Interactive right-aligned update button (`h = 26`, `r = 6`) shared by sidebar bottom-right
/// and collapsed topbar: shows nothing when idle/up-to-date; click to download with live
/// inline progress fill, then click again to restart into the new version.
fn draw_update_button(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    right_edge: f32,
    y: f32,
    max_w: f32,
    hits: &mut HitMap,
) -> f32 {
    let t = state.theme;
    let f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let h = 26.0;

    enum Mode {
        Available(String),
        Progress { label: String, pct: Option<u8> },
        Restart(String),
        Retry,
    }

    let mode = match state.update_state {
        UpdateState::Available(info) => Mode::Available(format!("更新 v{}", info.version)),
        UpdateState::Downloading {
            progress, stage, ..
        } => {
            let label = match stage {
                DownloadStage::Downloading => match progress {
                    Some(pct) => format!("下载 {pct}%"),
                    None => "下载中…".to_string(),
                },
                DownloadStage::Verifying => "校验中…".to_string(),
                DownloadStage::Installing => "安装中…".to_string(),
            };
            Mode::Progress {
                label,
                pct: *progress,
            }
        }
        UpdateState::ReadyToRestart(_) => Mode::Restart("重启更新".to_string()),
        UpdateState::Error(_) => Mode::Retry,
        UpdateState::Idle | UpdateState::Checking | UpdateState::UpToDate => return 0.0,
    };

    let (raw_label, has_icon) = match &mode {
        Mode::Available(s) | Mode::Restart(s) => (s.as_str(), true),
        Mode::Progress { label, .. } => (label.as_str(), false),
        Mode::Retry => ("重试更新", false),
    };
    let icon_pad = if has_icon { 15.0 } else { 0.0 };
    let text_avail = (max_w - 16.0 - icon_pad).max(24.0);
    let label = truncate_to_width(frame, f, raw_label, text_avail);
    let tw = frame.measure(f, &label);
    let bw = (tw + 16.0 + icon_pad).clamp(62.0_f32.min(max_w), max_w);
    let btn = Rect::new(right_edge - bw, y, bw, h);
    let hovered = is_hovered(state.hover_pos, btn);

    match mode {
        Mode::Available(_) => {
            let bg = if hovered {
                t.accent.alpha(if t.is_dark { 0.28 } else { 0.18 })
            } else {
                t.accent_dim
            };
            frame.rounded(btn, 6.0, bg);
            stroke_rounded_clean(frame, btn, 6.0, 1.0, t.accent.alpha(0.35));
            let content_w = icon_pad + tw;
            let start_x = btn.x + (btn.w - content_w) * 0.5;
            draw_icon(
                frame,
                Icon::Download,
                Rect::new(start_x - 2.0, btn.y + 5.0, 16.0, 16.0),
                t.accent,
            );
            frame.text(
                f,
                (start_x + icon_pad, text_baseline_in(frame, f, btn)),
                &label,
                t.accent,
                btn,
            );
            hits.items.push((btn, HitAction::SettingsUpdateAction));
        }
        Mode::Progress { pct, .. } => {
            frame.rounded(btn, 6.0, control_track(t));
            let frac = f32::from(pct.unwrap_or(18)).clamp(6.0, 100.0) / 100.0;
            let fill_w = (btn.w * frac).max(6.0);
            let fill_col = t.accent_solid.alpha(if t.is_dark { 0.36 } else { 0.22 });
            frame.rect_clipped(
                Rect::new(btn.x, btn.y, fill_w, btn.h),
                [6.0, 0.0, 0.0, 6.0],
                fill_col,
                btn,
            );
            stroke_rounded_clean(frame, btn, 6.0, 1.0, t.accent.alpha(0.45));
            frame.text(
                f,
                (btn.x + (btn.w - tw) * 0.5, text_baseline_in(frame, f, btn)),
                &label,
                t.accent,
                btn,
            );
        }
        Mode::Restart(_) => {
            let bg = if hovered {
                t.accent_solid.mix(rgb(255, 255, 255), 0.12)
            } else {
                t.accent_solid
            };
            let fg = t.accent_on_solid;
            frame.rounded(btn, 6.0, bg);
            let content_w = icon_pad + tw;
            let start_x = btn.x + (btn.w - content_w) * 0.5;
            draw_icon(
                frame,
                Icon::Refresh,
                Rect::new(start_x - 2.0, btn.y + 5.0, 16.0, 16.0),
                fg,
            );
            frame.text(
                f,
                (start_x + icon_pad, text_baseline_in(frame, f, btn)),
                &label,
                fg,
                btn,
            );
            hits.items.push((btn, HitAction::SettingsUpdateAction));
        }
        Mode::Retry => {
            let bg = t.danger.alpha(if hovered { 0.20 } else { 0.12 });
            frame.rounded(btn, 6.0, bg);
            stroke_rounded_clean(frame, btn, 6.0, 1.0, t.danger.alpha(0.40));
            frame.text(
                f,
                (btn.x + (btn.w - tw) * 0.5, text_baseline_in(frame, f, btn)),
                &label,
                t.danger,
                btn,
            );
            hits.items.push((btn, HitAction::SettingsUpdateAction));
        }
    }

    bw
}

/// Collapsed horizontal tab toolbar integrated into the frameless titlebar:
/// `[Sidebar]` + horizontal tabs + draggable gap + `[+]` `[⚙]` `|` `[−] [□] [×]`.
fn draw_collapsed_topbar(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let btn_y = rect.y + ((rect.h - 26.0) * 0.5).round();
    let toggle_btn = Rect::new(8.0, btn_y, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        toggle_btn,
        Icon::Sidebar,
        false,
        hits,
        HitAction::ToggleSidebar,
    );

    let win_left = draw_window_controls(frame, state, rect, 8.0, hits);
    frame.rect(
        Rect::new(win_left - 8.0, rect.y + (rect.h - 14.0) * 0.5, 1.0, 14.0),
        t.border,
    );
    let settings_btn = Rect::new(win_left - 41.0, btn_y, 26.0, 26.0);
    let new_btn = Rect::new(win_left - 71.0, btn_y, 26.0, 26.0);
    let update_w = draw_update_button(frame, state, new_btn.x - 6.0, btn_y, 118.0, hits);
    let right_reserved = (rect.w - new_btn.x) + if update_w > 0.0 { update_w + 14.0 } else { 8.0 };
    let strip_x = 40.0;
    let strip_w = (rect.w - strip_x - right_reserved).max(0.0);
    let strip_rect = Rect::new(strip_x, 0.0, strip_w, rect.h);
    let capacity = ((strip_w + 4.0) / 136.0) as usize;
    let range = hits.tabs.visible(
        strip_rect,
        capacity,
        state.workspace.tabs.len(),
        state.workspace.active_tab,
    );
    let ui_13 = Font::ui(TYPE_BODY);
    let step = ((strip_w + 4.0) / range.len().max(1) as f32)
        .floor()
        .min(184.0);
    let pill_h = 28.0;
    let pill_y = rect.y + ((rect.h - pill_h) * 0.5).round();
    let hovered_idx = state.hover_pos.and_then(|(hx, hy)| {
        for (slot, idx) in range.clone().enumerate() {
            let r = Rect::new(
                strip_x + slot as f32 * step,
                pill_y,
                (step - 4.0).max(60.0),
                pill_h,
            );
            if rect_contains(r, hx, hy) {
                return Some(idx);
            }
        }
        None
    });

    for (slot, idx) in range.clone().enumerate() {
        let tab = &state.workspace.tabs[idx];
        let (title, cwd) = state.workspace.tab_header(tab);
        let pill = Rect::new(
            strip_x + slot as f32 * step,
            pill_y,
            (step - 4.0).max(60.0),
            pill_h,
        );
        let active = idx == state.workspace.active_tab;
        let hovered = hovered_idx == Some(idx);

        if active {
            draw_selected_pill(frame, pill, t, rect);
        } else if hovered {
            frame.rounded(pill, 6.0, t.hover);
        }

        let icon_r = Rect::new(pill.x + 6.0, pill.y + 6.0, 16.0, 16.0);
        let icon_col = if active {
            t.accent
        } else if hovered {
            t.text
        } else {
            t.text_secondary
        };
        draw_icon(frame, Icon::Terminal, icon_r, icon_col);

        let show_close = hovered && state.workspace.tabs.len() > 1;
        let text_left = pill.x + 26.0;
        let text_right = if show_close {
            pill.x + pill.w - 24.0
        } else {
            pill.x + pill.w - 8.0
        };
        let text_clip = Rect::new(
            text_left,
            pill.y,
            (text_right - text_left).max(10.0),
            pill.h,
        );
        let f = if active {
            ui_13.weight(FontWeight::MEDIUM)
        } else {
            ui_13
        };
        let baseline = text_baseline_in(frame, f, pill);
        frame.text(
            f,
            (text_left, baseline),
            &title,
            if active || hovered {
                t.text
            } else {
                t.text_secondary
            },
            text_clip,
        );
        let tw = frame.measure(f, &title);
        let cwd_x = text_left + tw + 6.0;
        if !cwd.is_empty() && cwd_x + 12.0 < text_right {
            let avail = text_right - cwd_x;
            let fitted = truncate_to_width(frame, ui_13, &cwd, avail);
            let cwd_col = if active {
                t.text_secondary
            } else {
                t.text_tertiary
            };
            frame.text(ui_13, (cwd_x, baseline), &fitted, cwd_col, text_clip);
        }

        // Hairline divider between two plain tabs (`Toolbar.tsx:148`).
        let next_plain = idx + 1 < range.end
            && state.workspace.active_tab != idx + 1
            && hovered_idx != Some(idx + 1);
        if !active && !hovered && next_plain {
            let div_col = if t.is_dark {
                rgba(230, 237, 243, 38)
            } else {
                rgba(31, 35, 40, 36)
            };
            frame.rect(
                Rect::new(pill.x + pill.w + 2.0, pill.y + 6.0, 1.0, 16.0),
                div_col,
            );
        }

        hits.tab_rows.push((idx, pill));
        hits.items.push((pill, HitAction::SelectTab(idx)));

        if show_close {
            let close_r = Rect::new(pill.x + pill.w - 22.0, pill.y + 4.0, 20.0, 20.0);
            draw_icon_button(
                frame,
                state,
                close_r,
                Icon::Close,
                false,
                hits,
                HitAction::CloseTab(idx),
            );
        }
    }

    draw_icon_button(
        frame,
        state,
        new_btn,
        Icon::Plus,
        false,
        hits,
        HitAction::NewTab,
    );
    draw_icon_button(
        frame,
        state,
        settings_btn,
        Icon::Gear,
        state.settings_open,
        hits,
        HitAction::ToggleSettings,
    );
}

/// Winc / CPUI borderless tinted-blue selected tab row (`r = 6`, matching Flint & Winc).
fn draw_selected_pill(frame: &mut Frame<'_>, rect: Rect, t: &Theme, _clip: Rect) {
    frame.rounded(rect, 6.0, t.selected);
}

#[allow(clippy::too_many_arguments)]
fn draw_pane_card(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    pane: &PtyPane,
    card: Rect,
    is_active: bool,
    dim_inactive: bool,
    is_zoomed: bool,
    multi_pane: bool,
    is_titlebar: bool,
    has_window_controls: bool,
    cell_w: f32,
    line_h: f32,
    baseline_off: f32,
    hits: &mut HitMap,
) -> (Rect, Option<Rect>) {
    let t = state.theme;

    // `Panes.tsx:167`: in dark themes, focused pane stays deepest (`#0d1117`); inactive panes
    // lift a tiny step lighter (`mix(bg, white, 0.03)`). In light themes, focused is pure white.
    let card_bg = if dim_inactive {
        if t.is_dark {
            t.term_bg.mix(Color::hex(0xffffff), 0.028)
        } else {
            t.pane_inactive
        }
    } else {
        t.term_bg
    };

    // Subtle Winc 1px card border (`border_strong` highlights active pane when split).
    let rim_col = if multi_pane && is_active {
        t.border_strong
    } else {
        t.border
    };

    // Rounded card — header and terminal share ONE seamless surface (NO divider rule).
    frame.rounded(card, CARD_RADIUS, card_bg);
    stroke_rounded_clean(frame, card, CARD_RADIUS, 1.0, rim_col);

    // Pane header (`32px`, `Panes.tsx:24`).
    let header = Rect::new(card.x, card.y, card.w, PANE_HEADER_H);
    let icon_r = Rect::new(header.x + 11.0, header.y + 8.0, 16.0, 16.0);
    let title_col = if dim_inactive {
        t.text_secondary
    } else {
        t.text
    };
    let cwd_col = if dim_inactive {
        t.text_tertiary
    } else {
        t.text_secondary
    };
    draw_icon(frame, Icon::Terminal, icon_r, title_col);

    let show_controls = is_active || is_hovered(state.hover_pos, card);
    let min_w = if has_window_controls { 250.0 } else { 180.0 };
    let draw_pane_btns = show_controls && card.w > min_w;
    let pane_btns_w = if draw_pane_btns {
        if multi_pane { 102.0 } else { 54.0 }
    } else {
        8.0
    };
    let win_btns_w = if has_window_controls {
        if draw_pane_btns { 104.0 } else { 96.0 }
    } else {
        0.0
    };
    let controls_w = pane_btns_w + win_btns_w;
    let text_left = header.x + 31.0;
    let text_clip = Rect::new(
        text_left,
        header.y,
        (header.w - 31.0 - controls_w).max(20.0),
        header.h,
    );
    let title_font = Font::ui(TYPE_BODY).weight(FontWeight::MEDIUM);
    let cwd_font = Font::ui(TYPE_BODY);
    let (title, cwd) = pane.pane_title_parts();
    let title_w = frame.measure(title_font, &title);
    let baseline = text_baseline_in(frame, title_font, header);
    frame.text(
        title_font,
        (text_left, baseline),
        &title,
        title_col,
        text_clip,
    );
    if !cwd.is_empty() {
        let cwd_x = text_left + title_w + 6.0;
        let avail = (text_clip.x + text_clip.w) - cwd_x;
        if avail > 16.0 {
            let fitted = truncate_to_width(frame, cwd_font, &cwd, avail);
            frame.text(cwd_font, (cwd_x, baseline), &fitted, cwd_col, text_clip);
        }
    }

    // Register card body BEFORE header drag & buttons so buttons win hit-testing.
    hits.items.push((card, HitAction::PaneBody(pane.id)));
    if is_titlebar {
        hits.items
            .push((header, HitAction::TitlebarDrag(Some(pane.id))));
    }

    // Aligned with `nex/src/workspace/Panes.tsx`: when the sidebar is open off macOS,
    // the top-right pane's header holds the frameless window controls at its far right.
    let mut pane_btn_right = header.x + header.w - 6.0;
    if has_window_controls {
        let win_left = draw_window_controls(frame, state, header, 4.0, hits);
        if show_controls && card.w > 260.0 {
            frame.rect(
                Rect::new(win_left - 6.0, header.y + 9.0, 1.0, 14.0),
                t.border,
            );
        }
        pane_btn_right = win_left - 11.0;
    }

    // `Panes.tsx:274`: 24px buttons placed 24px apart (0px gap) on focused/hovered pane.
    if draw_pane_btns {
        let mut bx = pane_btn_right - 24.0;
        let by = header.y + 4.0;
        if multi_pane {
            draw_icon_button(
                frame,
                state,
                Rect::new(bx, by, 24.0, 24.0),
                Icon::Close,
                false,
                hits,
                HitAction::PaneClose(pane.id),
            );
            bx -= 24.0;
            draw_icon_button(
                frame,
                state,
                Rect::new(bx, by, 24.0, 24.0),
                Icon::Zoom,
                is_zoomed,
                hits,
                HitAction::PaneZoom(pane.id),
            );
            bx -= 24.0;
        }
        draw_icon_button(
            frame,
            state,
            Rect::new(bx, by, 24.0, 24.0),
            Icon::SplitDown,
            false,
            hits,
            HitAction::PaneSplitDown(pane.id),
        );
        bx -= 24.0;
        draw_icon_button(
            frame,
            state,
            Rect::new(bx, by, 24.0, 24.0),
            Icon::SplitRight,
            false,
            hits,
            HitAction::PaneSplitRight(pane.id),
        );
    }

    let (pad_x, pad_y) = state.config.pane_padding.xy();
    let grid = Rect::new(
        card.x + pad_x,
        card.y + PANE_HEADER_H + pad_y,
        (card.w - pad_x * 2.0).max(cell_w),
        (card.h - PANE_HEADER_H - pad_y * 2.0).max(line_h),
    );

    let cursor_rect = draw_terminal_grid(
        frame,
        state,
        pane,
        grid,
        card_bg,
        is_active,
        dim_inactive,
        cell_w,
        line_h,
        baseline_off,
        hits,
    );

    // Thin-at-rest scrollbar over the right padding (aligned with ELYTerminal `src/term/scrollbar.rs`).
    let (history, screen, offset) = pane.scroll_span();
    if history > 0 && grid.h >= 36.0 {
        let track = Rect::new(
            card.x + card.w - 11.0,
            grid.y + 2.0,
            9.0,
            (grid.h - 4.0).max(20.0),
        );
        let share = screen as f32 / (history + screen) as f32;
        let thumb_h = (track.h * share).clamp(24.0, track.h);
        let ratio = 1.0 - (offset as f32 / history as f32);
        let thumb_y = track.y + (track.h - thumb_h) * ratio;
        let busy = state.dragging_scrollbar == Some(pane.id) || is_hovered(state.hover_pos, track);
        let thumb_w = if busy { 5.5 } else { 2.5 };
        let thumb_x = card.x + card.w - 3.5 - thumb_w;
        let thumb_col = if busy {
            t.text.alpha(0.42)
        } else {
            t.text.alpha(0.20)
        };
        frame.rounded(
            Rect::new(thumb_x, thumb_y, thumb_w, thumb_h),
            thumb_w * 0.5,
            thumb_col,
        );
        hits.scrollbars.push(ScrollbarHit {
            pane_id: pane.id,
            track,
            thumb_h,
            history,
        });
    }

    (grid, cursor_rect)
}

/// Private Use Area glyphs (Nerd Font icons, excluding Powerline `U+E0B0..=U+E0D7`
/// and box-drawing/block elements) may borrow 1 spare cell when followed by a blank space
/// with matching background (aligned with Winc `view/terminal/grid.rs`).
fn is_pua_icon(c: char) -> bool {
    !matches!(c, '\u{e0b0}'..='\u{e0d7}')
        && matches!(
            c,
            '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'
        )
}

#[derive(Clone, Copy)]
struct GridCell {
    row: i32,
    col: usize,
    wide: bool,
    c: char,
    fg: Color,
    bg: Option<Color>,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    hidden: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_terminal_grid(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    pane: &PtyPane,
    grid: Rect,
    card_bg: Color,
    is_active: bool,
    dim_inactive: bool,
    cell_w: f32,
    line_h: f32,
    baseline_off: f32,
    hits: &mut HitMap,
) -> Option<Rect> {
    let t = state.theme;
    let base_font = Font::mono(state.config.font_size);
    // `Panes.tsx:148`: subtle 0.18 inactive content dim (never washed out).
    let dim_factor = if dim_inactive { 0.18 } else { 0.0 };

    let term = pane.term.lock();
    let content = term.renderable_content();
    let display_offset = content.display_offset as i32;
    let selection = content.selection;
    let cursor = content.cursor;
    let screen_lines = term.screen_lines();

    let mut cells = Vec::with_capacity(screen_lines.saturating_mul(term.columns()));
    for indexed in content.display_iter {
        let row = indexed.point.line.0 + display_offset;
        if row < 0 || row as usize >= screen_lines {
            continue;
        }
        let col = indexed.point.column.0;
        let cell = indexed.cell;
        let flags = cell.flags;

        if flags.contains(CellFlags::WIDE_CHAR_SPACER) {
            continue;
        }

        let mut fg = resolve_ansi_color(cell.fg, t, true, flags.contains(CellFlags::BOLD));
        let mut bg = resolve_ansi_color(cell.bg, t, false, false);
        let mut bg_is_default = matches!(cell.bg, AnsiColor::Named(NamedColor::Background));

        if flags.contains(CellFlags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
            bg_is_default = false;
        }
        if flags.contains(CellFlags::DIM) {
            fg = Theme::dim_color(fg, card_bg, 0.42);
        }
        if dim_factor > 0.0 {
            fg = Theme::dim_color(fg, card_bg, dim_factor);
            if !bg_is_default {
                bg = Theme::dim_color(bg, card_bg, dim_factor);
            }
        }

        let is_selected = selection
            .as_ref()
            .is_some_and(|sel| sel.contains_cell(&indexed, cursor.point, cursor.shape));

        let bg_fill = if is_selected {
            Some(t.tt_selection_bg)
        } else if !bg_is_default {
            Some(bg)
        } else {
            None
        };

        cells.push(GridCell {
            row,
            col,
            wide: flags.contains(CellFlags::WIDE_CHAR),
            c: cell.c,
            fg,
            bg: bg_fill,
            bold: flags.contains(CellFlags::BOLD),
            italic: flags.contains(CellFlags::ITALIC),
            underline: flags.contains(CellFlags::UNDERLINE),
            strikeout: flags.contains(CellFlags::STRIKEOUT),
            hidden: flags.contains(CellFlags::HIDDEN),
        });
    }

    let cursor_row = cursor.point.line.0 + display_offset;
    let cursor_col = cursor.point.column.0;
    let cursor_in_view = cursor_row >= 0 && (cursor_row as usize) < screen_lines;
    let cursor_col_color = if state.window_focused {
        t.tt_cursor
    } else {
        t.text_tertiary
    };
    let solid_block_cursor =
        is_active && cursor_in_view && state.cursor_visible && cursor.shape == CursorShape::Block;

    let mut ascii_buf = String::with_capacity(128);
    let mut run_start_col: usize = 0;
    let mut run_row: i32 = -1;
    let mut run_fg = t.tt_fg;
    let mut run_font = base_font;

    let flush_run = |frame: &mut Frame<'_>,
                     buf: &mut String,
                     row: i32,
                     start_col: usize,
                     font: Font,
                     fg: Color| {
        if buf.is_empty() || row < 0 {
            buf.clear();
            return;
        }
        let x = grid.x + start_col as f32 * cell_w;
        let baseline = grid.y + row as f32 * line_h + baseline_off;
        frame.cell_ascii_run(font, (x, baseline), cell_w, buf, fg, grid);
        buf.clear();
    };

    frame.within(grid, |frame| {
        // Pass 1: paint ALL backgrounds & selection fills first so wide chars / Nerd Font icons
        // are never clipped by the following cell's background (matching Winc `view/terminal.rs`).
        for cell in &cells {
            if let Some(bg_col) = cell.bg {
                let x = grid.x + cell.col as f32 * cell_w;
                let y = grid.y + cell.row as f32 * line_h;
                let span_w = cell_w * if cell.wide { 2.0 } else { 1.0 };
                frame.rect(Rect::new(x, y, span_w, line_h), bg_col);
            }
        }

        // Solid block cursor is drawn before glyphs so the character under it renders crisp & inverted.
        if solid_block_cursor {
            let cx = grid.x + cursor_col as f32 * cell_w;
            let cy = grid.y + cursor_row as f32 * line_h;
            let cursor_wide = cells
                .iter()
                .find(|c| c.row == cursor_row && c.col == cursor_col)
                .is_some_and(|c| c.wide);
            let cw = cell_w * if cursor_wide { 2.0 } else { 1.0 };
            frame.rounded(
                Rect::new(cx, cy + 1.0, cw, (line_h - 2.0).max(4.0)),
                2.0,
                cursor_col_color,
            );
        }

        // Pass 2: draw all glyphs, underlines, and strikeouts.
        for i in 0..cells.len() {
            let cell = cells[i];
            let x = grid.x + cell.col as f32 * cell_w;
            let y = grid.y + cell.row as f32 * line_h;
            let span_w = cell_w * if cell.wide { 2.0 } else { 1.0 };
            let on_block_cursor =
                solid_block_cursor && cell.row == cursor_row && cell.col == cursor_col;
            let fg = if on_block_cursor { card_bg } else { cell.fg };

            let mut cell_font = base_font;
            if cell.bold {
                cell_font = cell_font.weight(FontWeight::BOLD);
            }
            if cell.italic {
                cell_font = cell_font.italic();
            }

            if !cell.hidden && cell.c != '\0' {
                if !cell.wide && cell.c.is_ascii() && !cell.c.is_ascii_control() {
                    let contiguous = !ascii_buf.is_empty()
                        && cell.row == run_row
                        && cell.col == run_start_col + ascii_buf.len()
                        && fg == run_fg
                        && cell_font == run_font;
                    if !contiguous {
                        flush_run(
                            frame,
                            &mut ascii_buf,
                            run_row,
                            run_start_col,
                            run_font,
                            run_fg,
                        );
                        run_row = cell.row;
                        run_start_col = cell.col;
                        run_fg = fg;
                        run_font = cell_font;
                    }
                    ascii_buf.push(cell.c);
                } else {
                    flush_run(
                        frame,
                        &mut ascii_buf,
                        run_row,
                        run_start_col,
                        run_font,
                        run_fg,
                    );
                    if cell.c != ' ' {
                        let spare = if !cell.wide && is_pua_icon(cell.c) {
                            let next_is_spare_space = cells.get(i + 1).is_some_and(|next| {
                                next.row == cell.row
                                    && next.col == cell.col + 1
                                    && next.c == ' '
                                    && next.bg == cell.bg
                                    && !next.underline
                                    && !next.strikeout
                            });
                            usize::from(next_is_spare_space)
                        } else {
                            0
                        };
                        let span = if cell.wide {
                            CellSpan::new(2)
                        } else if spare > 0 {
                            CellSpan::new(1).with_spare(spare)
                        } else {
                            CellSpan::new(1)
                        };
                        frame.cell_char_in(
                            cell_font,
                            (x, y + baseline_off),
                            cell_w,
                            span,
                            cell.c,
                            fg,
                            grid,
                        );
                    }
                }
            } else {
                flush_run(
                    frame,
                    &mut ascii_buf,
                    run_row,
                    run_start_col,
                    run_font,
                    run_fg,
                );
            }

            if cell.underline {
                flush_run(
                    frame,
                    &mut ascii_buf,
                    run_row,
                    run_start_col,
                    run_font,
                    run_fg,
                );
                frame.rect(Rect::new(x, y + baseline_off + 2.0, span_w, 1.0), fg);
            }
            if cell.strikeout {
                flush_run(
                    frame,
                    &mut ascii_buf,
                    run_row,
                    run_start_col,
                    run_font,
                    run_fg,
                );
                frame.rect(Rect::new(x, y + line_h * 0.5, span_w, 1.0), fg);
            }
        }
        flush_run(
            frame,
            &mut ascii_buf,
            run_row,
            run_start_col,
            run_font,
            run_fg,
        );

        // Pass 3: Cursor overlay (respects live DECSCUSR shapes from nvim/TUI apps) + IME preedit.
        let cursor_rect = if cursor_in_view {
            let cx = grid.x + cursor_col as f32 * cell_w;
            let cy = grid.y + cursor_row as f32 * line_h;
            let r = Rect::new(cx, cy, cell_w, line_h);
            if cursor.shape != CursorShape::Hidden {
                if !is_active {
                    // Inactive pane shows quiet hollow outline cursor (matching Rex/nex).
                    frame.stroke_rounded(
                        Rect::new(
                            cx + 0.5,
                            cy + 1.0,
                            (cell_w - 1.0).max(4.0),
                            (line_h - 2.0).max(4.0),
                        ),
                        1.5,
                        StrokeStyle::new(1.0),
                        t.tt_cursor.alpha(0.65),
                        grid,
                    );
                } else if state.cursor_visible && !solid_block_cursor {
                    match cursor.shape {
                        CursorShape::Beam => {
                            frame.rounded(
                                Rect::new(cx, cy + 1.0, 2.0, (line_h - 2.0).max(4.0)),
                                1.0,
                                cursor_col_color,
                            );
                        }
                        CursorShape::Underline => {
                            frame.rect(
                                Rect::new(cx, cy + line_h - 2.0, cell_w, 2.0),
                                cursor_col_color,
                            );
                        }
                        CursorShape::HollowBlock => {
                            frame.stroke_rounded(
                                Rect::new(
                                    cx + 0.5,
                                    cy + 1.0,
                                    (cell_w - 1.0).max(4.0),
                                    (line_h - 2.0).max(4.0),
                                ),
                                2.0,
                                StrokeStyle::new(1.0),
                                cursor_col_color,
                                grid,
                            );
                        }
                        CursorShape::Block | CursorShape::Hidden => {}
                    }
                }
            }

            // Inline Fcitx / system IME preedit composition overlay right at cursor.
            if is_active && !state.preedit.is_empty() {
                let pre_w = (frame.measure(base_font, state.preedit) + 10.0).max(cell_w * 2.0);
                let pre_x = cx.min((grid.x + grid.w - pre_w).max(grid.x));
                let pre_rect = Rect::new(pre_x - 4.0, cy, pre_w, line_h);
                frame.rounded(pre_rect, 4.0, t.raised);
                frame.stroke_rounded(pre_rect, 4.0, StrokeStyle::new(1.0), t.accent, grid);
                frame.text(
                    base_font,
                    (pre_x + 1.0, cy + baseline_off),
                    state.preedit,
                    t.text,
                    pre_rect,
                );
                let caret_byte = state
                    .preedit
                    .floor_char_boundary(state.preedit_caret.min(state.preedit.len()));
                let caret_prefix = &state.preedit[..caret_byte];
                let caret_x = pre_x + 1.0 + frame.measure(base_font, caret_prefix);
                frame.rect(
                    Rect::new(caret_x, cy + 2.0, 1.5, (line_h - 4.0).max(4.0)),
                    t.accent,
                );
            }

            Some(r)
        } else {
            None
        };

        if display_offset > 0 {
            let msg = format!("↑ {display_offset}");
            let f = Font::ui(TYPE_CAPTION).weight(FontWeight::MEDIUM);
            let w = frame.measure(f, &msg) + 14.0;
            let pill = Rect::new(grid.x + grid.w - w - 10.0, grid.y + 4.0, w, 20.0);
            let pill_hovered = is_hovered(state.hover_pos, pill);
            frame.rounded(pill, 10.0, if pill_hovered { t.hover } else { t.raised });
            stroke_rounded_clean(frame, pill, 10.0, 1.0, t.border);
            frame.text(
                f,
                (pill.x + 7.0, text_baseline_in(frame, f, pill)),
                &msg,
                if pill_hovered {
                    t.text
                } else {
                    t.text_secondary
                },
                pill,
            );
            hits.items.push((pill, HitAction::ScrollToBottom(pane.id)));
        }

        cursor_rect
    })
}

/// Rex floating context menu (`radius.panel = 12`, `size.panelRow = 28`, matching user's screenshot).
fn draw_context_menu(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    menu: &ContextMenu,
    bounds: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    // Full-screen invisible catcher dismisses context menu on outside click.
    hits.items.push((bounds, HitAction::ContextDismiss));

    enum Entry {
        Item {
            label: &'static str,
            shortcut: &'static str,
            action: HitAction,
            disabled: bool,
        },
        Sep,
    }

    let entries: Vec<Entry> = match menu.kind {
        ContextMenuKind::Tab(idx) => {
            let len = state.workspace.tabs.len();
            vec![
                Entry::Item {
                    label: "新建标签",
                    shortcut: "Ctrl+Shift+T",
                    action: HitAction::NewTab,
                    disabled: false,
                },
                Entry::Sep,
                Entry::Item {
                    label: "上移标签",
                    shortcut: "",
                    action: HitAction::MoveTabUp(idx),
                    disabled: idx == 0,
                },
                Entry::Item {
                    label: "下移标签",
                    shortcut: "",
                    action: HitAction::MoveTabDown(idx),
                    disabled: idx + 1 >= len,
                },
                Entry::Sep,
                Entry::Item {
                    label: "关闭其他标签",
                    shortcut: "",
                    action: HitAction::CloseOtherTabs(idx),
                    disabled: len < 2,
                },
                Entry::Item {
                    label: "关闭标签",
                    shortcut: "Ctrl+Shift+W",
                    action: HitAction::CloseTab(idx),
                    disabled: false,
                },
            ]
        }
        ContextMenuKind::Pane(pane_id) => {
            let multi = state
                .workspace
                .active_tab()
                .is_some_and(|tab| tab.pane_count() > 1);
            let has_sel = state
                .workspace
                .panes
                .get(&pane_id)
                .and_then(PtyPane::selection_to_string)
                .is_some_and(|s| !s.is_empty());
            vec![
                Entry::Item {
                    label: "复制",
                    shortcut: "Ctrl+Shift+C",
                    action: HitAction::PaneCopy(pane_id),
                    disabled: !has_sel,
                },
                Entry::Item {
                    label: "粘贴",
                    shortcut: "Ctrl+Shift+V",
                    action: HitAction::PanePaste(pane_id),
                    disabled: false,
                },
                Entry::Item {
                    label: "全选",
                    shortcut: "",
                    action: HitAction::PaneSelectAll(pane_id),
                    disabled: false,
                },
                Entry::Sep,
                Entry::Item {
                    label: "向右分屏",
                    shortcut: "Ctrl+Shift+D",
                    action: HitAction::PaneSplitRight(pane_id),
                    disabled: false,
                },
                Entry::Item {
                    label: "向下分屏",
                    shortcut: "Ctrl+Shift+E",
                    action: HitAction::PaneSplitDown(pane_id),
                    disabled: false,
                },
                Entry::Item {
                    label: "放大 / 还原",
                    shortcut: "Ctrl+Shift+Z",
                    action: HitAction::PaneZoom(pane_id),
                    disabled: !multi,
                },
                Entry::Sep,
                Entry::Item {
                    label: "清空屏幕与历史",
                    shortcut: "Ctrl+Shift+K",
                    action: HitAction::PaneClear(pane_id),
                    disabled: false,
                },
                Entry::Item {
                    label: "重置终端",
                    shortcut: "",
                    action: HitAction::PaneReset(pane_id),
                    disabled: false,
                },
                Entry::Item {
                    label: "关闭分屏",
                    shortcut: "Ctrl+Shift+W",
                    action: HitAction::PaneClose(pane_id),
                    disabled: false,
                },
            ]
        }
    };

    let pad = 6.0;
    let row_h = 28.0;
    let sep_h = 9.0;
    let menu_w = 224.0;
    let menu_h = pad * 2.0
        + entries
            .iter()
            .map(|e| match e {
                Entry::Item { .. } => row_h,
                Entry::Sep => sep_h,
            })
            .sum::<f32>();

    let mx = menu.x.min((bounds.w - menu_w - 8.0).max(8.0)).max(8.0);
    // Flip upward above the pointer when near the bottom edge (matching Winc `popup_menu.rs`).
    let mut my = menu.y;
    if my + menu_h > bounds.h - 8.0 && my - menu_h >= 8.0 {
        my -= menu_h;
    }
    let my = my.clamp(8.0, (bounds.h - menu_h - 8.0).max(8.0));
    let panel = Rect::new(mx, my, menu_w, menu_h);

    // Multi-layer soft ambient shadow + Winc popover panel (`r = 8`, matching CPUI menus).
    draw_soft_shadow(frame, panel, 8.0, t.is_dark, false);
    let panel_bg = if t.is_dark { t.raised } else { t.term_bg };
    frame.rounded(panel, 8.0, panel_bg);
    stroke_rounded_clean(frame, panel, 8.0, 1.0, t.border);
    hits.items.push((panel, HitAction::SettingsNoop));

    let label_f = Font::ui(TYPE_BODY);
    let key_f = Font::ui(TYPE_CAPTION);
    let mut y = panel.y + pad;
    for entry in entries {
        match entry {
            Entry::Sep => {
                frame.rect(
                    Rect::new(panel.x + 10.0, y + 4.0, panel.w - 20.0, 1.0),
                    t.border,
                );
                y += sep_h;
            }
            Entry::Item {
                label,
                shortcut,
                action,
                disabled,
            } => {
                let r = Rect::new(panel.x + pad, y, panel.w - pad * 2.0, row_h);
                let hovered = !disabled && is_hovered(state.hover_pos, r);
                if hovered {
                    frame.rounded(r, 6.0, t.selected);
                }
                let text_col = if disabled { t.text_tertiary } else { t.text };
                let baseline = text_baseline_in(frame, label_f, r);
                frame.text(label_f, (r.x + 10.0, baseline), label, text_col, r);
                if !shortcut.is_empty() {
                    let sw = frame.measure(key_f, shortcut);
                    frame.text(
                        key_f,
                        (r.x + r.w - 10.0 - sw, baseline),
                        shortcut,
                        t.text_tertiary,
                        r,
                    );
                }
                if !disabled {
                    hits.items.push((r, action));
                }
                y += row_h;
            }
        }
    }
}

/// Two-column Rex Settings modal (`SettingsWindow.tsx` + `ThemesPage.tsx` + user's screenshot):
/// left category rail (`176px`) + right grouped rounded cards (`radius = 10`), visual theme tiles,
/// and `36×20` pill toggle switches.
fn draw_settings_modal(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    bounds: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    // Soft backdrop dims workspace behind the floating Settings window.
    frame.rect(bounds, rgba(0, 0, 0, if t.is_dark { 135 } else { 70 }));
    hits.items.push((bounds, HitAction::SettingsClose));

    let mw = 720.0_f32.min(bounds.w - 40.0);
    let mh = 504.0_f32.min(bounds.h - 40.0);
    let modal = Rect::new(
        ((bounds.w - mw) * 0.5).round(),
        ((bounds.h - mh) * 0.5).round(),
        mw,
        mh,
    );

    // Multi-layer diffused lift shadow + Winc / CPUI Settings modal (`radius_lg = 10`).
    draw_soft_shadow(frame, modal, 10.0, t.is_dark, true);
    let nav_bg = t.bg;
    let detail_bg = if t.is_dark { t.sidebar } else { t.term_bg };
    frame.rounded(modal, 10.0, detail_bg);
    hits.items.push((modal, HitAction::SettingsNoop));

    // Left navigation rail (up to `176px`, shrinks smoothly on narrow windows).
    let nav_w = (mw - 440.0).clamp(112.0, 176.0);
    let nav_rect = Rect::new(modal.x, modal.y, nav_w, modal.h);
    frame.rect_clipped(nav_rect, [10.0, 0.0, 0.0, 10.0], nav_bg, modal);
    frame.rect(Rect::new(modal.x + nav_w, modal.y, 1.0, modal.h), t.border);

    let header_h = 48.0;
    let nav_header = Rect::new(nav_rect.x + 16.0, nav_rect.y, nav_w - 32.0, header_h);
    let nav_title_f = Font::ui(TYPE_BODY).weight(FontWeight::SEMIBOLD);
    frame.text(
        nav_title_f,
        (
            nav_header.x,
            text_baseline_in(frame, nav_title_f, nav_header),
        ),
        "设置",
        t.text_secondary,
        nav_rect,
    );

    let nav_items: &[(SettingsPage, &str, Icon)] = &[
        (SettingsPage::General, "通用", Icon::Gear),
        (SettingsPage::Themes, "主题", Icon::Palette),
        (SettingsPage::Terminal, "终端", Icon::Terminal),
    ];

    let mut ny = nav_rect.y + header_h + 2.0;
    let nav_f = Font::ui(TYPE_BODY);
    for &(page, label, icon) in nav_items {
        let row = Rect::new(nav_rect.x + 10.0, ny, nav_w - 20.0, 32.0);
        let selected = state.settings_page == page;
        let hovered = is_hovered(state.hover_pos, row);
        if selected {
            frame.rounded(row, 6.0, t.selected);
        } else if hovered {
            frame.rounded(row, 6.0, t.hover);
        }

        // Restrained monochrome line icon (aligned with Winc / CPUI / sidebar tabs).
        let icon_r = Rect::new(row.x + 8.0, row.y + 8.0, 16.0, 16.0);
        let icon_col = if selected {
            t.accent
        } else if hovered {
            t.text
        } else {
            t.text_secondary
        };
        draw_icon(frame, icon, icon_r, icon_col);

        let f = if selected {
            nav_f.weight(FontWeight::MEDIUM)
        } else {
            nav_f
        };
        frame.text(
            f,
            (row.x + 30.0, text_baseline_in(frame, f, row)),
            label,
            if selected || hovered {
                t.text
            } else {
                t.text_secondary
            },
            row,
        );
        hits.items.push((row, HitAction::SettingsNav(page)));
        ny += 36.0;
    }

    // Bottom version footnote inside nav rail.
    let foot_f = Font::ui(TYPE_CAPTION);
    let ver_note = format!("Forge v{CURRENT_VERSION}");
    frame.text(
        foot_f,
        (nav_rect.x + 16.0, nav_rect.y + nav_rect.h - 16.0),
        &ver_note,
        t.text_tertiary,
        nav_rect,
    );

    // Right detail area.
    let content = Rect::new(
        modal.x + nav_w + 1.0,
        modal.y,
        modal.w - nav_w - 1.0,
        modal.h,
    );
    let page_title = match state.settings_page {
        SettingsPage::General => "通用",
        SettingsPage::Themes => "主题",
        SettingsPage::Terminal => "终端",
    };
    let content_header = Rect::new(content.x + 24.0, content.y, content.w - 64.0, header_h);
    let title_f = Font::ui(TYPE_TITLE).weight(FontWeight::SEMIBOLD);
    frame.text(
        title_f,
        (
            content_header.x,
            text_baseline_in(frame, title_f, content_header),
        ),
        page_title,
        t.text,
        content,
    );
    let close_r = Rect::new(content.x + content.w - 38.0, content.y + 11.0, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        close_r,
        Icon::Close,
        false,
        hits,
        HitAction::SettingsClose,
    );

    let body = Rect::new(
        content.x + 24.0,
        content.y + header_h + 4.0,
        content.w - 48.0,
        content.h - header_h - 20.0,
    );

    match state.settings_page {
        SettingsPage::General => draw_settings_general(frame, state, body, hits),
        SettingsPage::Themes => draw_settings_themes(frame, state, body, hits),
        SettingsPage::Terminal => draw_settings_terminal(frame, state, body, modal, hits),
    }

    // Outer modal rim drawn last so it crisply frames both columns.
    stroke_rounded_clean(frame, modal, 10.0, 1.0, t.border);
}

fn draw_settings_card(frame: &mut Frame<'_>, rect: Rect, t: &Theme) {
    frame.rounded(rect, 8.0, settings_card_bg(t));
    stroke_rounded_clean(frame, rect, 8.0, 1.0, t.border);
}

fn draw_settings_general(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let label_f = Font::ui(TYPE_BODY);

    // Section 1: Window & Layout (4 uniform 40px rows, matching Flint's top card rhythm)
    frame.text(
        sec_f,
        (body.x + 2.0, body.y + 12.0),
        "窗口与布局",
        t.text_secondary,
        body,
    );
    let card1 = Rect::new(body.x, body.y + 22.0, body.w, FORM_ROW_H * 4.0);
    draw_settings_card(frame, card1, t);

    let r1 = Rect::new(card1.x, card1.y, card1.w, FORM_ROW_H);
    frame.text(
        label_f,
        (r1.x + 14.0, text_baseline_in(frame, label_f, r1)),
        "显示左侧垂直标签栏",
        t.text,
        r1,
    );
    draw_toggle_switch(
        frame,
        Rect::new(r1.x + r1.w - 50.0, r1.y + (r1.h - 20.0) * 0.5, 36.0, 20.0),
        state.config.sidebar_visible,
        t,
        hits,
        HitAction::SettingsToggleSidebarDefault,
    );
    frame.rect(
        Rect::new(card1.x + 14.0, card1.y + FORM_ROW_H, card1.w - 28.0, 1.0),
        t.border,
    );

    let r2 = Rect::new(card1.x, card1.y + FORM_ROW_H, card1.w, FORM_ROW_H);
    frame.text(
        label_f,
        (r2.x + 14.0, text_baseline_in(frame, label_f, r2)),
        "非激活分屏自动柔暗",
        t.text,
        r2,
    );
    draw_toggle_switch(
        frame,
        Rect::new(r2.x + r2.w - 50.0, r2.y + (r2.h - 20.0) * 0.5, 36.0, 20.0),
        state.config.fade_inactive,
        t,
        hits,
        HitAction::SettingsToggleFadeInactive,
    );
    frame.rect(
        Rect::new(
            card1.x + 14.0,
            card1.y + FORM_ROW_H * 2.0,
            card1.w - 28.0,
            1.0,
        ),
        t.border,
    );

    let r3 = Rect::new(card1.x, card1.y + FORM_ROW_H * 2.0, card1.w, FORM_ROW_H);
    frame.text(
        label_f,
        (r3.x + 14.0, text_baseline_in(frame, label_f, r3)),
        "终端内边距",
        t.text,
        r3,
    );
    let pad_seg = Rect::new(
        r3.x + r3.w - 178.0,
        r3.y + (r3.h - SETTINGS_CTRL_H) * 0.5,
        164.0,
        SETTINGS_CTRL_H,
    );
    draw_segmented_three(
        frame,
        state,
        pad_seg,
        [
            (
                "紧凑",
                state.config.pane_padding == PanePadding::Compact,
                HitAction::SettingsPanePadding(PanePadding::Compact),
            ),
            (
                "适中",
                state.config.pane_padding == PanePadding::Normal,
                HitAction::SettingsPanePadding(PanePadding::Normal),
            ),
            (
                "宽松",
                state.config.pane_padding == PanePadding::Relaxed,
                HitAction::SettingsPanePadding(PanePadding::Relaxed),
            ),
        ],
        hits,
    );
    frame.rect(
        Rect::new(
            card1.x + 14.0,
            card1.y + FORM_ROW_H * 3.0,
            card1.w - 28.0,
            1.0,
        ),
        t.border,
    );

    let r4 = Rect::new(card1.x, card1.y + FORM_ROW_H * 3.0, card1.w, FORM_ROW_H);
    frame.text(
        label_f,
        (r4.x + 14.0, text_baseline_in(frame, label_f, r4)),
        "配置文件",
        t.text,
        r4,
    );
    let path_txt = "~/.config/forge/config.toml";
    let mono_f = Font::mono(TYPE_LABEL);
    let pw = frame.measure(mono_f, path_txt);
    frame.text(
        mono_f,
        (r4.x + r4.w - 14.0 - pw, text_baseline_in(frame, mono_f, r4)),
        path_txt,
        t.text_secondary,
        r4,
    );

    // Section 2: Software Update & Network (aligned 1:1 with Flint's "软件更新与网络" card)
    let y2 = card1.y + card1.h + 18.0;
    frame.text(
        sec_f,
        (body.x + 2.0, y2 + 12.0),
        "软件更新与网络",
        t.text_secondary,
        body,
    );
    let card2 = Rect::new(body.x, y2 + 22.0, body.w, FORM_ROW_H * 3.0);
    draw_settings_card(frame, card2, t);

    // Row 1: Single-line version + button-integrated update status & live progress (aligned with Flint)
    let u1 = Rect::new(card2.x, card2.y, card2.w, FORM_ROW_H);
    let ver_label = "当前版本";
    frame.text(
        label_f,
        (u1.x + 14.0, text_baseline_in(frame, label_f, u1)),
        ver_label,
        t.text,
        u1,
    );
    let ver_label_w = frame.measure(label_f, ver_label);
    let btn_f = Font::ui(TYPE_LABEL);
    frame.text(
        btn_f,
        (
            u1.x + 14.0 + ver_label_w + 8.0,
            text_baseline_in(frame, btn_f, u1),
        ),
        &format!("v{CURRENT_VERSION}"),
        t.text_secondary,
        u1,
    );

    match state.update_state {
        UpdateState::Downloading {
            progress: Some(pct),
            stage: DownloadStage::Downloading,
            ..
        } => {
            let label = format!("下载 {pct}%");
            let bw = 96.0;
            let btn_r = Rect::new(
                u1.x + u1.w - bw - 14.0,
                u1.y + (u1.h - SETTINGS_CTRL_H) * 0.5,
                bw,
                SETTINGS_CTRL_H,
            );
            draw_progress_pill(frame, btn_r, &label, *pct, t);
        }
        _ => {
            let (btn_label, btn_accent, btn_muted) = match state.update_state {
                UpdateState::Idle => ("检查更新".to_string(), false, false),
                UpdateState::UpToDate => ("已是最新".to_string(), false, true),
                UpdateState::Checking => ("检查中…".to_string(), false, true),
                UpdateState::Available(info) => (format!("更新 v{}", info.version), true, false),
                UpdateState::Downloading { stage, .. } => {
                    let lbl = match stage {
                        DownloadStage::Downloading => "下载中…",
                        DownloadStage::Verifying => "校验中…",
                        DownloadStage::Installing => "安装中…",
                    };
                    (lbl.to_string(), false, true)
                }
                UpdateState::ReadyToRestart(_) => ("重启更新".to_string(), true, false),
                UpdateState::Error(_) => ("重试".to_string(), false, false),
            };
            let bw = (frame.measure(btn_f, &btn_label) + 28.0).clamp(76.0, 140.0);
            let btn_r = Rect::new(
                u1.x + u1.w - bw - 14.0,
                u1.y + (u1.h - SETTINGS_CTRL_H) * 0.5,
                bw,
                SETTINGS_CTRL_H,
            );
            if let UpdateState::Error(err) = state.update_state {
                let err_max = (btn_r.x - (u1.x + 14.0 + ver_label_w + 76.0)).max(60.0);
                let fitted_err = truncate_to_width(frame, btn_f, err, err_max);
                let ew = frame.measure(btn_f, &fitted_err);
                frame.text(
                    btn_f,
                    (btn_r.x - ew - 10.0, text_baseline_in(frame, btn_f, u1)),
                    &fitted_err,
                    t.danger,
                    u1,
                );
            }
            draw_action_pill(
                frame,
                state,
                btn_r,
                &btn_label,
                btn_accent,
                btn_muted,
                hits,
                HitAction::SettingsUpdateAction,
            );
        }
    }

    frame.rect(
        Rect::new(card2.x + 14.0, card2.y + FORM_ROW_H, card2.w - 28.0, 1.0),
        t.border,
    );

    // Row 2: Auto silent update (uniform 44px matching Flint)
    let u2 = Rect::new(card2.x, card2.y + FORM_ROW_H, card2.w, FORM_ROW_H);
    if state.supports_silent_auto {
        let auto_on = state.config.update_mode == UpdateMode::Auto;
        let next_mode = if auto_on {
            UpdateMode::Prompt
        } else {
            UpdateMode::Auto
        };
        frame.text(
            label_f,
            (u2.x + 14.0, text_baseline_in(frame, label_f, u2)),
            "自动静默更新",
            t.text,
            u2,
        );
        draw_toggle_switch(
            frame,
            Rect::new(u2.x + u2.w - 50.0, u2.y + (u2.h - 20.0) * 0.5, 36.0, 20.0),
            auto_on,
            t,
            hits,
            HitAction::SettingsUpdateMode(next_mode),
        );
    } else {
        frame.text(
            label_f,
            (u2.x + 14.0, text_baseline_in(frame, label_f, u2)),
            "软件更新方式",
            t.text,
            u2,
        );
        let managed = "RPM 包管理器托管";
        let mw = frame.measure(btn_f, managed);
        frame.text(
            btn_f,
            (u2.x + u2.w - 14.0 - mw, text_baseline_in(frame, btn_f, u2)),
            managed,
            t.text_secondary,
            u2,
        );
    }

    frame.rect(
        Rect::new(
            card2.x + 14.0,
            card2.y + FORM_ROW_H * 2.0,
            card2.w - 28.0,
            1.0,
        ),
        t.border,
    );

    // Row 3: Network proxy summary (uniform 44px matching Flint)
    let u3 = Rect::new(card2.x, card2.y + FORM_ROW_H * 2.0, card2.w, FORM_ROW_H);
    frame.text(
        label_f,
        (u3.x + 14.0, text_baseline_in(frame, label_f, u3)),
        "网络代理",
        t.text,
        u3,
    );
    let proxy_txt = state.proxy_summary.unwrap_or("直连 · 跟随系统");
    let proxy_max_w = (u3.w - 110.0).max(80.0);
    let fitted_proxy = truncate_to_width(frame, btn_f, proxy_txt, proxy_max_w);
    let proxy_w = frame.measure(btn_f, &fitted_proxy);
    frame.text(
        btn_f,
        (
            u3.x + u3.w - 14.0 - proxy_w,
            text_baseline_in(frame, btn_f, u3),
        ),
        &fitted_proxy,
        t.text_secondary,
        u3,
    );
}

/// Visual Theme tiles directly modeled after Rex's Settings ▸ Themes (`media_1798630603894`)
/// and `huacnlee/nex` `ThemesPage.tsx`: 3-way appearance + 4 Light + 4 Dark preview cards.
fn draw_settings_themes(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let sec_sub_f = Font::ui(TYPE_LABEL);
    let label_f = Font::ui(TYPE_BODY);
    let effective_dark = state.config.theme.is_dark(state.system_dark);

    // 1. Appearance 3-way mode card (System / Light / Dark)
    let mode_card = Rect::new(
        body.x,
        body.y,
        body.w,
        if body.h < 320.0 {
            36.0
        } else {
            FORM_ROW_H + 4.0
        },
    );
    let gap = if body.h < 372.0 { 8.0 } else { 16.0 };
    let card_h = ((body.h - mode_card.h) * 0.5 - gap - 20.0)
        .floor()
        .clamp(84.0, 128.0);
    draw_settings_card(frame, mode_card, t);
    frame.text(
        label_f,
        (
            mode_card.x + 14.0,
            text_baseline_in(frame, label_f, mode_card),
        ),
        "外观模式",
        t.text,
        mode_card,
    );
    let seg_r = Rect::new(
        mode_card.x + mode_card.w - 190.0,
        mode_card.y + (mode_card.h - SETTINGS_CTRL_H) * 0.5,
        176.0,
        SETTINGS_CTRL_H,
    );
    draw_segmented_triple(
        frame,
        state,
        seg_r,
        [
            ("跟随系统", ThemeMode::System),
            ("浅色", ThemeMode::Light),
            ("深色", ThemeMode::Dark),
        ],
        state.config.theme,
        hits,
    );

    // 2. Light themes row — Flint muted section heading + subtle "— 当前生效" suffix
    let light_y = mode_card.y + mode_card.h + gap;
    frame.text(
        sec_f,
        (body.x + 2.0, light_y + 12.0),
        "浅色主题",
        t.text_secondary,
        body,
    );
    if !effective_dark {
        let lw = frame.measure(sec_f, "浅色主题");
        frame.text(
            sec_sub_f,
            (body.x + 2.0 + lw + 6.0, light_y + 12.0),
            "— 当前生效",
            t.text_tertiary,
            body,
        );
    }
    let light_card = Rect::new(body.x, light_y + 20.0, body.w, card_h);
    draw_settings_card(frame, light_card, t);
    let mut light_list: Vec<&'static Theme> = LIGHT_THEMES.to_vec();
    if state.config.light_theme == ALPINE_MILK.id {
        light_list.push(&ALPINE_MILK);
    }
    draw_theme_row(
        frame,
        light_card,
        &light_list,
        &state.config.light_theme,
        t,
        hits,
        false,
    );

    // 3. Dark themes row
    let dark_y = light_card.y + light_card.h + gap;
    frame.text(
        sec_f,
        (body.x + 2.0, dark_y + 12.0),
        "深色主题",
        t.text_secondary,
        body,
    );
    if effective_dark {
        let dw = frame.measure(sec_f, "深色主题");
        frame.text(
            sec_sub_f,
            (body.x + 2.0 + dw + 6.0, dark_y + 12.0),
            "— 当前生效",
            t.text_tertiary,
            body,
        );
    }
    let dark_card = Rect::new(body.x, dark_y + 20.0, body.w, card_h);
    draw_settings_card(frame, dark_card, t);
    let mut dark_list: Vec<&'static Theme> = DARK_THEMES.to_vec();
    if state.config.dark_theme == BASALT_SHORE.id {
        dark_list.push(&BASALT_SHORE);
    }
    draw_theme_row(
        frame,
        dark_card,
        &dark_list,
        &state.config.dark_theme,
        t,
        hits,
        true,
    );
}

fn draw_theme_row(
    frame: &mut Frame<'_>,
    card: Rect,
    themes: &[&'static Theme],
    selected_id: &str,
    ui_theme: &Theme,
    hits: &mut HitMap,
    is_dark_row: bool,
) {
    let count = themes.len() as f32;
    let pad_x = if card.w < 400.0 { 8.0 } else { 16.0 };
    let gap = if card.w < 400.0 { 8.0 } else { 14.0 };
    let tile_w = ((card.w - pad_x * 2.0 - gap * (count - 1.0)) / count).floor();
    let tile_h = (card.h - 36.0).clamp(46.0, 68.0);
    let y = card.y + ((card.h - tile_h - 24.0) * 0.5).floor().max(8.0);
    for (i, &preview) in themes.iter().enumerate() {
        let x = card.x + pad_x + i as f32 * (tile_w + gap);
        let rect = Rect::new(x, y, tile_w, tile_h);
        let selected = preview.id == selected_id;
        let action = if is_dark_row {
            HitAction::SettingsDarkTheme(preview.id)
        } else {
            HitAction::SettingsLightTheme(preview.id)
        };
        draw_theme_tile(
            frame,
            rect,
            preview,
            preview.name,
            selected,
            ui_theme,
            hits,
            action,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_theme_tile(
    frame: &mut Frame<'_>,
    rect: Rect,
    preview: &Theme,
    name: &str,
    selected: bool,
    ui_theme: &Theme,
    hits: &mut HitMap,
    action: HitAction,
) {
    // Inner preview card always keeps its crisp 1px edge; selected state adds a concentric
    // outer 2px accent ring with a clean 2px breathing gap (matching Rex `media_1798630603894`).
    frame.rounded(rect, 8.0, preview.term_bg);
    let tile_rim = if preview.is_dark {
        rgba(255, 255, 255, 28)
    } else {
        rgba(0, 0, 0, 28)
    };
    stroke_rounded_clean(frame, rect, 8.0, 1.0, tile_rim);
    if selected {
        let ring = Rect::new(rect.x - 4.0, rect.y - 4.0, rect.w + 8.0, rect.h + 8.0);
        stroke_rounded_clean(frame, ring, 12.0, 2.0, ui_theme.accent_solid);
    }

    // `Aa` (`TYPE_TITLE` = 15px semibold)
    let aa_f = Font::ui(TYPE_TITLE).weight(FontWeight::SEMIBOLD);
    let top_row = Rect::new(rect.x, rect.y + 13.0, rect.w, 20.0);
    frame.text(
        aa_f,
        (rect.x + 10.0, text_baseline_in(frame, aa_f, top_row)),
        "Aa",
        preview.tt_fg,
        rect,
    );
    // `~/` pill badge (horizontally + vertically centered inside badge)
    let badge = Rect::new(rect.x + 41.0, rect.y + 14.0, 26.0, 18.0);
    frame.rounded(badge, 4.0, preview.tt_fg);
    let badge_f = Font::mono(TYPE_CAPTION).weight(FontWeight::BOLD);
    let bw = frame.measure(badge_f, "~/");
    frame.text(
        badge_f,
        (
            badge.x + (badge.w - bw) * 0.5,
            text_baseline_in(frame, badge_f, badge),
        ),
        "~/",
        preview.term_bg,
        badge,
    );
    // Cursor bar pill
    frame.rounded(
        Rect::new(rect.x + 73.0, rect.y + 14.0, 8.0, 18.0),
        3.0,
        preview.tt_cursor,
    );

    // 6 ANSI palette dots along bottom row
    let mut dx = rect.x + 10.0;
    let dy = rect.y + 45.0;
    let step = ((rect.w - 20.0 - 11.0) / 5.0).min(14.5);
    for idx in [0usize, 1, 2, 3, 4, 5] {
        frame.rounded(Rect::new(dx, dy, 11.0, 11.0), 5.5, preview.ansi[idx]);
        dx += step;
    }

    // Caption below tile (`TYPE_CAPTION` = 11px)
    let cap_f = Font::ui(TYPE_CAPTION).weight(if selected {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    });
    let fitted = truncate_to_width(frame, cap_f, name, rect.w + 4.0);
    let cw = frame.measure(cap_f, &fitted);
    frame.text(
        cap_f,
        (rect.x + (rect.w - cw) * 0.5, rect.y + rect.h + 21.0),
        &fitted,
        if selected {
            ui_theme.text
        } else {
            ui_theme.text_secondary
        },
        Rect::new(rect.x - 4.0, rect.y, rect.w + 8.0, rect.h + 28.0),
    );

    hits.items.push((
        Rect::new(rect.x - 3.0, rect.y - 3.0, rect.w + 6.0, rect.h + 28.0),
        action,
    ));
}

fn draw_settings_terminal(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    modal: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let label_f = Font::ui(TYPE_BODY);
    let ctrl_f = Font::ui(TYPE_LABEL);
    let val_f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let row_h = FORM_ROW_H;

    // Section 1: 排版 (3 symmetrical 44px rows: Font select, Font size, Line height)
    frame.text(
        sec_f,
        (body.x + 2.0, body.y + 12.0),
        "排版",
        t.text_secondary,
        body,
    );
    let card1 = Rect::new(body.x, body.y + 22.0, body.w, row_h * 3.0);
    draw_settings_card(frame, card1, t);

    // Row 1: Terminal font dropdown select (Winc / CPUI 28px select trigger)
    let r1 = Rect::new(card1.x, card1.y, card1.w, row_h);
    frame.text(
        label_f,
        (r1.x + 14.0, text_baseline_in(frame, label_f, r1)),
        "终端字体",
        t.text,
        r1,
    );
    let select_w = 224.0_f32.min((r1.w - 110.0).max(140.0));
    let select_r = Rect::new(
        r1.x + r1.w - 14.0 - select_w,
        r1.y + (r1.h - SETTINGS_CTRL_H) * 0.5,
        select_w,
        SETTINGS_CTRL_H,
    );
    let cur_font = if state.config.font_family.is_empty() {
        "JetBrains Mono（内置）"
    } else {
        state.config.font_family.as_str()
    };
    let select_hovered = is_hovered(state.hover_pos, select_r);
    let select_bg = if select_hovered && !state.font_dropdown_open {
        t.hover
    } else {
        control_surface(t)
    };
    frame.rounded(select_r, 6.0, select_bg);
    stroke_rounded_clean(
        frame,
        select_r,
        6.0,
        1.0,
        if state.font_dropdown_open {
            t.accent
        } else {
            t.border_strong
        },
    );
    let fitted_font = truncate_to_width(frame, ctrl_f, cur_font, (select_r.w - 34.0).max(40.0));
    frame.text(
        ctrl_f,
        (select_r.x + 10.0, text_baseline_in(frame, ctrl_f, select_r)),
        &fitted_font,
        t.text,
        select_r,
    );
    let chev_r = Rect::new(
        select_r.x + select_r.w - 22.0,
        select_r.y + (select_r.h - 14.0) * 0.5,
        14.0,
        14.0,
    );
    draw_icon(
        frame,
        Icon::ChevronDown,
        chev_r,
        if state.font_dropdown_open {
            t.accent
        } else {
            t.text_secondary
        },
    );
    hits.items
        .push((select_r, HitAction::SettingsFontDropdownToggle));
    frame.rect(
        Rect::new(card1.x + 14.0, card1.y + row_h, card1.w - 28.0, 1.0),
        t.border,
    );

    // Row 2: Font size
    let r2 = Rect::new(card1.x, card1.y + row_h, card1.w, row_h);
    frame.text(
        label_f,
        (r2.x + 14.0, text_baseline_in(frame, label_f, r2)),
        "终端字号",
        t.text,
        r2,
    );
    let minus_r = Rect::new(
        r2.x + r2.w - 118.0,
        r2.y + (r2.h - SETTINGS_CTRL_H) * 0.5,
        SETTINGS_CTRL_H,
        SETTINGS_CTRL_H,
    );
    let plus_r = Rect::new(
        r2.x + r2.w - 42.0,
        r2.y + (r2.h - SETTINGS_CTRL_H) * 0.5,
        SETTINGS_CTRL_H,
        SETTINGS_CTRL_H,
    );
    draw_stepper_button(
        frame,
        state,
        minus_r,
        false,
        hits,
        HitAction::SettingsFontSmaller,
    );
    let size_txt = format!("{} pt", state.config.font_size.round() as i32);
    let sw = frame.measure(val_f, &size_txt);
    let mid_x = (minus_r.x + minus_r.w + plus_r.x) * 0.5;
    frame.text(
        val_f,
        (mid_x - sw * 0.5, text_baseline_in(frame, val_f, r2)),
        &size_txt,
        t.text,
        r2,
    );
    draw_stepper_button(
        frame,
        state,
        plus_r,
        true,
        hits,
        HitAction::SettingsFontLarger,
    );
    frame.rect(
        Rect::new(card1.x + 14.0, card1.y + row_h * 2.0, card1.w - 28.0, 1.0),
        t.border,
    );

    // Row 3: Line height %
    let r3 = Rect::new(card1.x, card1.y + row_h * 2.0, card1.w, row_h);
    frame.text(
        label_f,
        (r3.x + 14.0, text_baseline_in(frame, label_f, r3)),
        "行距",
        t.text,
        r3,
    );
    let lh_minus = Rect::new(
        r3.x + r3.w - 118.0,
        r3.y + (r3.h - SETTINGS_CTRL_H) * 0.5,
        SETTINGS_CTRL_H,
        SETTINGS_CTRL_H,
    );
    let lh_plus = Rect::new(
        r3.x + r3.w - 42.0,
        r3.y + (r3.h - SETTINGS_CTRL_H) * 0.5,
        SETTINGS_CTRL_H,
        SETTINGS_CTRL_H,
    );
    draw_stepper_button(
        frame,
        state,
        lh_minus,
        false,
        hits,
        HitAction::SettingsLineHeightSmaller,
    );
    let lh_txt = format!("{}%", state.config.line_height_pct);
    let lw = frame.measure(val_f, &lh_txt);
    let lh_mid = (lh_minus.x + lh_minus.w + lh_plus.x) * 0.5;
    frame.text(
        val_f,
        (lh_mid - lw * 0.5, text_baseline_in(frame, val_f, r3)),
        &lh_txt,
        t.text,
        r3,
    );
    draw_stepper_button(
        frame,
        state,
        lh_plus,
        true,
        hits,
        HitAction::SettingsLineHeightLarger,
    );

    // Section 2: 光标与交互 (3 symmetrical 44px rows, matching Flint's 3+3 rhythm)
    let y2 = card1.y + card1.h + 18.0;
    frame.text(
        sec_f,
        (body.x + 2.0, y2 + 12.0),
        "光标与交互",
        t.text_secondary,
        body,
    );
    let card2 = Rect::new(body.x, y2 + 22.0, body.w, row_h * 3.0);
    draw_settings_card(frame, card2, t);

    // Row 1: Cursor style
    let c1 = Rect::new(card2.x, card2.y, card2.w, row_h);
    frame.text(
        label_f,
        (c1.x + 14.0, text_baseline_in(frame, label_f, c1)),
        "光标样式",
        t.text,
        c1,
    );
    let cur_seg = Rect::new(
        c1.x + c1.w - 190.0,
        c1.y + (c1.h - SETTINGS_CTRL_H) * 0.5,
        176.0,
        SETTINGS_CTRL_H,
    );
    draw_segmented_three(
        frame,
        state,
        cur_seg,
        [
            (
                "竖线",
                state.config.cursor_style == CursorStylePref::Bar,
                HitAction::SettingsCursorStyle(CursorStylePref::Bar),
            ),
            (
                "方块",
                state.config.cursor_style == CursorStylePref::Block,
                HitAction::SettingsCursorStyle(CursorStylePref::Block),
            ),
            (
                "下划线",
                state.config.cursor_style == CursorStylePref::Underline,
                HitAction::SettingsCursorStyle(CursorStylePref::Underline),
            ),
        ],
        hits,
    );
    frame.rect(
        Rect::new(card2.x + 14.0, card2.y + row_h, card2.w - 28.0, 1.0),
        t.border,
    );

    // Row 2: Cursor blink
    let c2 = Rect::new(card2.x, card2.y + row_h, card2.w, row_h);
    frame.text(
        label_f,
        (c2.x + 14.0, text_baseline_in(frame, label_f, c2)),
        "光标闪烁",
        t.text,
        c2,
    );
    draw_toggle_switch(
        frame,
        Rect::new(c2.x + c2.w - 50.0, c2.y + (c2.h - 20.0) * 0.5, 36.0, 20.0),
        state.config.cursor_blink,
        t,
        hits,
        HitAction::SettingsToggleBlink,
    );
    frame.rect(
        Rect::new(card2.x + 14.0, card2.y + row_h * 2.0, card2.w - 28.0, 1.0),
        t.border,
    );

    // Row 3: Copy on select
    let c3 = Rect::new(card2.x, card2.y + row_h * 2.0, card2.w, row_h);
    frame.text(
        label_f,
        (c3.x + 14.0, text_baseline_in(frame, label_f, c3)),
        "选中文本自动复制",
        t.text,
        c3,
    );
    draw_toggle_switch(
        frame,
        Rect::new(c3.x + c3.w - 50.0, c3.y + (c3.h - 20.0) * 0.5, 36.0, 20.0),
        state.config.copy_on_select,
        t,
        hits,
        HitAction::SettingsToggleCopyOnSelect,
    );

    // Floating dropdown popover when open (anchored directly beneath `select_r`).
    if state.font_dropdown_open {
        // Click outside popover dismisses cleanly without activating controls underneath.
        hits.items.push((modal, HitAction::SettingsFontDropdownClose));
        hits.items
            .push((select_r, HitAction::SettingsFontDropdownToggle));

        let item_h = 30.0_f32;
        let pad = 5.0_f32;
        let total_items = 1 + state.mono_fonts.len();
        let content_h = (pad * 2.0 + total_items as f32 * item_h - 2.0).max(item_h + pad * 2.0);
        let avail_h = (modal.y + modal.h - (select_r.y + select_r.h + 4.0) - 12.0).max(96.0);
        let pop_h = content_h.min(228.0).min(avail_h);
        let pop_w = select_r.w;
        let pop = Rect::new(select_r.x, select_r.y + select_r.h + 4.0, pop_w, pop_h);

        let pop_bg = if t.is_dark { t.sidebar } else { t.term_bg };
        draw_soft_shadow(frame, pop, 8.0, t.is_dark, false);
        frame.rounded(pop, 8.0, pop_bg);
        stroke_rounded_clean(frame, pop, 8.0, 1.0, t.border_strong);
        hits.items.push((pop, HitAction::SettingsNoop));
        hits.font_list_rect = Some(pop);

        let inner = Rect::new(pop.x + 1.0, pop.y + 1.0, pop.w - 2.0, pop.h - 2.0);
        let max_scroll = (content_h - inner.h).max(0.0);
        hits.font_list_max_scroll = max_scroll;
        let scroll = state.font_list_scroll.clamp(0.0, max_scroll);
        let (pr, pg, pb) = (
            (pop_bg.r * 255.0).round() as u8,
            (pop_bg.g * 255.0).round() as u8,
            (pop_bg.b * 255.0).round() as u8,
        );

        frame.within(inner, |frame| {
            for idx in 0..total_items {
                let ry = inner.y + pad + idx as f32 * item_h - scroll;
                if ry + item_h < inner.y || ry > inner.y + inner.h {
                    continue;
                }
                let row = Rect::new(inner.x + pad, ry, inner.w - pad * 2.0, item_h - 2.0);
                let (name, is_selected, action) = if idx == 0 {
                    (
                        "JetBrains Mono（内置）",
                        state.config.font_family.is_empty(),
                        HitAction::SettingsFontFamily(None),
                    )
                } else {
                    let font_name = state.mono_fonts[idx - 1].as_str();
                    (
                        font_name,
                        state.config.font_family.eq_ignore_ascii_case(font_name),
                        HitAction::SettingsFontFamily(Some(idx - 1)),
                    )
                };

                let hovered = is_hovered(state.hover_pos, row);
                if is_selected {
                    frame.rounded(row, 6.0, t.selected);
                } else if hovered {
                    frame.rounded(row, 6.0, t.hover);
                }

                let f = if is_selected {
                    ctrl_f.weight(FontWeight::MEDIUM)
                } else {
                    ctrl_f
                };
                let fitted = truncate_to_width(frame, f, name, (row.w - 34.0).max(40.0));
                frame.text(
                    f,
                    (row.x + 10.0, text_baseline_in(frame, f, row)),
                    &fitted,
                    t.text,
                    row,
                );
                if is_selected {
                    let chk = Rect::new(
                        row.x + row.w - 22.0,
                        row.y + (row.h - 14.0) * 0.5,
                        14.0,
                        14.0,
                    );
                    draw_icon(frame, Icon::Check, chk, t.accent);
                }
                let hit_top = row.y.max(inner.y);
                let hit_bot = (row.y + row.h).min(inner.y + inner.h);
                if hit_bot > hit_top + 2.0 {
                    hits.items
                        .push((Rect::new(row.x, hit_top, row.w, hit_bot - hit_top), action));
                }
            }

            let fade_h = 20.0_f32;
            let steps = 10usize;
            let band_h = fade_h / steps as f32;
            if scroll > 0.5 {
                for s in 0..steps {
                    let k = 1.0 - (s as f32 / steps as f32);
                    let alpha = (k * k * 240.0) as u8;
                    frame.rect(
                        Rect::new(inner.x, inner.y + s as f32 * band_h, inner.w, band_h + 0.5),
                        rgba(pr, pg, pb, alpha),
                    );
                }
            }
            if scroll + 0.5 < max_scroll {
                let base_y = inner.y + inner.h - fade_h;
                for s in 0..steps {
                    let k = (s + 1) as f32 / steps as f32;
                    let alpha = (k * k * 240.0) as u8;
                    frame.rect(
                        Rect::new(inner.x, base_y + s as f32 * band_h, inner.w, band_h + 0.5),
                        rgba(pr, pg, pb, alpha),
                    );
                }
            }
        });
        stroke_rounded_clean(frame, pop, 8.0, 1.0, t.border_strong);
    }
}

/// CPUI-aligned `36×20` capsule toggle switch (`accent_solid` on / `border_strong` off / `#fff` thumb).
fn draw_toggle_switch(
    frame: &mut Frame<'_>,
    rect: Rect,
    on: bool,
    t: &Theme,
    hits: &mut HitMap,
    action: HitAction,
) {
    let track = if on { t.accent_solid } else { t.border_strong };
    frame.rounded(rect, rect.h * 0.5, track);
    let knob = 16.0;
    let kx = if on {
        rect.x + rect.w - knob - 2.0
    } else {
        rect.x + 2.0
    };
    let ky = rect.y + (rect.h - knob) * 0.5;
    frame.rounded(
        Rect::new(kx, ky, knob, knob),
        knob * 0.5,
        rgb(255, 255, 255),
    );
    hits.items.push((rect, action));
}

fn draw_segmented_triple(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    options: [(&str, ThemeMode); 3],
    active_mode: ThemeMode,
    hits: &mut HitMap,
) {
    draw_segmented_three(
        frame,
        state,
        rect,
        [
            (
                options[0].0,
                active_mode == options[0].1,
                HitAction::SettingsAppearance(options[0].1),
            ),
            (
                options[1].0,
                active_mode == options[1].1,
                HitAction::SettingsAppearance(options[1].1),
            ),
            (
                options[2].0,
                active_mode == options[2].1,
                HitAction::SettingsAppearance(options[2].1),
            ),
        ],
        hits,
    );
}

/// CPUI / Winc segmented control (`h = 28`, `r = 6` track, `3px` inset, `10px` side padding per item).
fn draw_segmented_three(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    options: [(&str, bool, HitAction); 3],
    hits: &mut HitMap,
) {
    let t = state.theme;
    frame.rounded(rect, 6.0, control_track(t));
    let label_f = Font::ui(TYPE_LABEL);
    let raw_w: [f32; 3] = [
        frame.measure(label_f, options[0].0) + 20.0,
        frame.measure(label_f, options[1].0) + 20.0,
        frame.measure(label_f, options[2].0) + 20.0,
    ];
    let sum_w = (raw_w[0] + raw_w[1] + raw_w[2]).max(1.0);
    let inset = 3.0;
    let inner_w = rect.w - inset * 2.0;
    let mut x = rect.x + inset;
    for (i, (label, active, action)) in options.into_iter().enumerate() {
        let seg_w = if i == 2 {
            (rect.x + rect.w - inset) - x
        } else {
            (inner_w * (raw_w[i] / sum_w)).round()
        };
        let r = Rect::new(x, rect.y + inset, seg_w, rect.h - inset * 2.0);
        if active {
            frame.rounded(r, 4.0, control_surface(t));
            if !t.is_dark {
                stroke_rounded_clean(frame, r, 4.0, 1.0, rgba(0, 0, 0, 14));
            }
        } else if is_hovered(state.hover_pos, r) {
            frame.rounded(r, 4.0, t.hover);
        }
        let f = label_f.weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        });
        let w = frame.measure(f, label);
        frame.text(
            f,
            (r.x + (r.w - w) * 0.5, text_baseline_in(frame, f, r)),
            label,
            if active { t.text } else { t.text_secondary },
            r,
        );
        hits.items.push((r, action));
        x += seg_w;
    }
}

/// Winc / Flint aligned outline / primary button (`h = 28`, `r = 6`, `14px` horizontal padding).
#[allow(clippy::too_many_arguments)]
fn draw_action_pill(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    label: &str,
    accent: bool,
    muted_text: bool,
    hits: &mut HitMap,
    action: HitAction,
) {
    let t = state.theme;
    let hovered = is_hovered(state.hover_pos, rect);
    let r = 6.0;
    let bg = if accent {
        t.accent_solid
    } else if hovered {
        t.hover
    } else {
        control_surface(t)
    };
    let fg = if accent {
        t.accent_on_solid
    } else if muted_text {
        t.text_secondary
    } else {
        t.text
    };
    frame.rounded(rect, r, bg);
    if !accent {
        stroke_rounded_clean(frame, rect, r, 1.0, t.border_strong);
    }
    let f = Font::ui(TYPE_LABEL).weight(if accent {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    });
    let w = frame.measure(f, label);
    frame.text(
        f,
        (
            rect.x + (rect.w - w) * 0.5,
            text_baseline_in(frame, f, rect),
        ),
        label,
        fg,
        rect,
    );
    hits.items.push((rect, action));
}

/// Inline progress-fill button (`h = 28`, `r = 6`, aligned with Flint's `update_progress_button`).
fn draw_progress_pill(frame: &mut Frame<'_>, rect: Rect, label: &str, pct: u8, t: &Theme) {
    frame.rounded(rect, 6.0, control_surface(t));
    let fill_w = ((rect.w - 2.0) * f32::from(pct.min(100)) / 100.0).max(0.0);
    if fill_w > 0.5 {
        let fill_col = t.accent_solid.alpha(if t.is_dark { 0.34 } else { 0.18 });
        frame.rect_clipped(
            Rect::new(rect.x + 1.0, rect.y + 1.0, fill_w, rect.h - 2.0),
            [5.0, 0.0, 0.0, 5.0],
            fill_col,
            rect,
        );
    }
    stroke_rounded_clean(
        frame,
        rect,
        6.0,
        1.0,
        t.accent.alpha(if t.is_dark { 0.48 } else { 0.38 }),
    );
    let f = Font::ui(TYPE_LABEL).weight(FontWeight::MEDIUM);
    let w = frame.measure(f, label);
    frame.text(
        f,
        (
            rect.x + (rect.w - w) * 0.5,
            text_baseline_in(frame, f, rect),
        ),
        label,
        t.accent,
        rect,
    );
}

/// CPUI-aligned `24×24` (`r = 6`) outline `−` / `+` stepper button centered on geometric `(cx, cy)`.
fn draw_stepper_button(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    is_plus: bool,
    hits: &mut HitMap,
    action: HitAction,
) {
    let t = state.theme;
    let hovered = is_hovered(state.hover_pos, rect);
    let r = 6.0;
    let bg = if hovered { t.hover } else { control_surface(t) };
    frame.rounded(rect, r, bg);
    stroke_rounded_clean(frame, rect, r, 1.0, t.border_strong);

    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let half = 3.8;
    let mut p = Path::new();
    p.move_to(cx - half, cy).line_to(cx + half, cy);
    if is_plus {
        p.move_to(cx, cy - half).line_to(cx, cy + half);
    }
    let style = StrokeStyle::new(1.35)
        .cap(LineCap::Round)
        .join(LineJoin::Round);
    frame.stroke_path(&p, style, t.text, rect);
    hits.items.push((rect, action));
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Sidebar,
    Plus,
    Terminal,
    SplitRight,
    SplitDown,
    Zoom,
    Close,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    Gear,
    Palette,
    Download,
    Refresh,
    ChevronDown,
    Check,
}

fn draw_icon_button(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    icon: Icon,
    active: bool,
    hits: &mut HitMap,
    action: HitAction,
) {
    let t = state.theme;
    let hovered = is_hovered(state.hover_pos, rect);
    if active {
        frame.rounded(rect, 6.0, t.selected);
    } else if hovered {
        frame.rounded(rect, 6.0, t.hover);
    }
    let color = if active || hovered {
        t.text
    } else {
        t.text_secondary
    };
    draw_icon(frame, icon, rect, color);
    hits.items.push((rect, action));
}

fn draw_icon(frame: &mut Frame<'_>, icon: Icon, rect: Rect, color: Color) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let style = StrokeStyle::new(1.25)
        .cap(LineCap::Round)
        .join(LineJoin::Round);
    let mut p = Path::new();
    match icon {
        Icon::Sidebar => {
            frame.stroke_rounded(
                Rect::new(cx - 5.8, cy - 4.6, 11.6, 9.2),
                1.8,
                style,
                color,
                rect,
            );
            p.move_to(cx - 2.0, cy - 4.4).line_to(cx - 2.0, cy + 4.4);
        }
        Icon::Plus => {
            p.move_to(cx - 4.3, cy).line_to(cx + 4.3, cy);
            p.move_to(cx, cy - 4.3).line_to(cx, cy + 4.3);
        }
        Icon::Terminal => {
            p.move_to(cx - 3.8, cy - 2.6)
                .line_to(cx - 1.0, cy)
                .line_to(cx - 3.8, cy + 2.6);
            p.move_to(cx + 0.6, cy + 2.6).line_to(cx + 3.8, cy + 2.6);
        }
        Icon::SplitRight => {
            frame.stroke_rounded(
                Rect::new(cx - 5.2, cy - 4.3, 10.4, 8.6),
                1.6,
                style,
                color,
                rect,
            );
            p.move_to(cx, cy - 4.1).line_to(cx, cy + 4.1);
        }
        Icon::SplitDown => {
            frame.stroke_rounded(
                Rect::new(cx - 5.2, cy - 4.3, 10.4, 8.6),
                1.6,
                style,
                color,
                rect,
            );
            p.move_to(cx - 5.0, cy).line_to(cx + 5.0, cy);
        }
        Icon::Zoom => {
            p.move_to(cx - 3.9, cy - 1.1)
                .line_to(cx - 3.9, cy - 3.9)
                .line_to(cx - 1.1, cy - 3.9);
            p.move_to(cx + 3.9, cy + 1.1)
                .line_to(cx + 3.9, cy + 3.9)
                .line_to(cx + 1.1, cy + 3.9);
            p.move_to(cx - 3.7, cy - 3.7).line_to(cx - 0.8, cy - 0.8);
            p.move_to(cx + 3.7, cy + 3.7).line_to(cx + 0.8, cy + 0.8);
        }
        Icon::Close => {
            p.move_to(cx - 3.7, cy - 3.7).line_to(cx + 3.7, cy + 3.7);
            p.move_to(cx + 3.7, cy - 3.7).line_to(cx - 3.7, cy + 3.7);
        }
        Icon::WindowMinimize => {
            p.move_to(cx - 4.2, cy).line_to(cx + 4.2, cy);
        }
        Icon::WindowMaximize => {
            // Optically balanced 7.2×7.2 subtle rounded square matching `−` (8.4) and `×` (7.4).
            frame.stroke_rounded(
                Rect::new(cx - 3.6, cy - 3.6, 7.2, 7.2),
                1.1,
                style,
                color,
                rect,
            );
            return;
        }
        Icon::WindowRestore => {
            frame.stroke_rounded(
                Rect::new(cx - 3.7, cy - 2.0, 5.7, 5.7),
                1.0,
                style,
                color,
                rect,
            );
            p.move_to(cx - 1.8, cy - 2.2)
                .line_to(cx - 1.8, cy - 3.7)
                .line_to(cx + 3.7, cy - 3.7)
                .line_to(cx + 3.7, cy + 1.8)
                .line_to(cx + 2.2, cy + 1.8);
        }
        Icon::Gear => {
            // Crisp 8-tooth Lucide/CPUI cog outline + center ring.
            let teeth = 8usize;
            let step = std::f32::consts::TAU / teeth as f32;
            let r_out = 5.7_f32;
            let r_in = 4.1_f32;
            let mut started = false;
            for i in 0..teeth {
                let base = i as f32 * step;
                let pts = [
                    (base - step * 0.28, r_in),
                    (base - step * 0.14, r_out),
                    (base + step * 0.14, r_out),
                    (base + step * 0.28, r_in),
                ];
                for (angle, radius) in pts {
                    let (s, c) = angle.sin_cos();
                    let px = cx + c * radius;
                    let py = cy + s * radius;
                    if !started {
                        p.move_to(px, py);
                        started = true;
                    } else {
                        p.line_to(px, py);
                    }
                }
            }
            p.close();
            p.move_to(cx + 1.9, cy);
            p.arc((cx, cy), 1.9, 0.0, std::f32::consts::TAU);
        }
        Icon::Palette => {
            // Crisp 2×2 rounded color swatch grid (unmistakable at 12–16px).
            let s = 3.8;
            let g = 1.6;
            let left = cx - s - g * 0.5;
            let top = cy - s - g * 0.5;
            let right = cx + g * 0.5;
            let bot = cy + g * 0.5;
            frame.rounded(Rect::new(left, top, s, s), 1.1, color);
            frame.rounded(Rect::new(right, top, s, s), 1.1, color.alpha(0.65));
            frame.rounded(Rect::new(left, bot, s, s), 1.1, color.alpha(0.65));
            frame.rounded(Rect::new(right, bot, s, s), 1.1, color.alpha(0.38));
            return;
        }
        Icon::Download => {
            // Crisp downward arrow into subtle tray baseline.
            p.move_to(cx, cy - 4.2).line_to(cx, cy + 2.2);
            p.move_to(cx - 2.7, cy - 0.5)
                .line_to(cx, cy + 2.2)
                .line_to(cx + 2.7, cy - 0.5);
            p.move_to(cx - 3.8, cy + 4.3).line_to(cx + 3.8, cy + 4.3);
        }
        Icon::Refresh => {
            // Clean 270° circular arrow for "Restart to update".
            let r = 4.1_f32;
            p.arc((cx, cy), r, -0.45, std::f32::consts::TAU - 1.35);
            p.move_to(cx + 1.3, cy - 4.5)
                .line_to(cx + 3.8, cy - 2.1)
                .line_to(cx + 1.1, cy - 1.3);
        }
        Icon::ChevronDown => {
            p.move_to(cx - 3.2, cy - 1.5)
                .line_to(cx, cy + 1.8)
                .line_to(cx + 3.2, cy - 1.5);
        }
        Icon::Check => {
            p.move_to(cx - 3.6, cy + 0.1)
                .line_to(cx - 1.0, cy + 2.8)
                .line_to(cx + 3.8, cy - 2.4);
        }
    }
    frame.stroke_path(&p, style, color, rect);
}

fn truncate_to_width(frame: &mut Frame<'_>, font: Font, text: &str, max_w: f32) -> String {
    if frame.measure(font, text) <= max_w {
        return text.to_string();
    }
    let dots_w = frame.measure(font, "...");
    if max_w <= dots_w {
        return String::new();
    }
    let limit = max_w - dots_w;
    let mut out = String::new();
    for ch in text.chars() {
        out.push(ch);
        if frame.measure(font, &out) > limit {
            out.pop();
            break;
        }
    }
    out.push_str("...");
    out
}

fn is_hovered(hover: Option<(f32, f32)>, rect: Rect) -> bool {
    hover.is_some_and(|(x, y)| rect_contains(rect, x, y))
}

fn resolve_ansi_color(color: AnsiColor, t: &Theme, is_fg: bool, bold: bool) -> Color {
    match color {
        AnsiColor::Spec(rgb_val) => rgb(rgb_val.r, rgb_val.g, rgb_val.b),
        AnsiColor::Indexed(idx) => {
            let idx = if is_fg && bold && idx < 8 {
                idx + 8
            } else {
                idx
            };
            t.indexed_color(idx)
        }
        AnsiColor::Named(named) => match named {
            NamedColor::Foreground | NamedColor::BrightForeground => t.tt_fg,
            NamedColor::DimForeground => Theme::dim_color(t.tt_fg, t.term_bg, 0.35),
            NamedColor::Background => t.term_bg,
            NamedColor::Cursor => t.tt_cursor,
            NamedColor::Black => t.ansi[if is_fg && bold { 8 } else { 0 }],
            NamedColor::Red => t.ansi[if is_fg && bold { 9 } else { 1 }],
            NamedColor::Green => t.ansi[if is_fg && bold { 10 } else { 2 }],
            NamedColor::Yellow => t.ansi[if is_fg && bold { 11 } else { 3 }],
            NamedColor::Blue => t.ansi[if is_fg && bold { 12 } else { 4 }],
            NamedColor::Magenta => t.ansi[if is_fg && bold { 13 } else { 5 }],
            NamedColor::Cyan => t.ansi[if is_fg && bold { 14 } else { 6 }],
            NamedColor::White => t.ansi[if is_fg && bold { 15 } else { 7 }],
            NamedColor::BrightBlack => t.ansi[8],
            NamedColor::BrightRed => t.ansi[9],
            NamedColor::BrightGreen => t.ansi[10],
            NamedColor::BrightYellow => t.ansi[11],
            NamedColor::BrightBlue => t.ansi[12],
            NamedColor::BrightMagenta => t.ansi[13],
            NamedColor::BrightCyan => t.ansi[14],
            NamedColor::BrightWhite => t.ansi[15],
            NamedColor::DimBlack => Theme::dim_color(t.ansi[0], t.term_bg, 0.35),
            NamedColor::DimRed => Theme::dim_color(t.ansi[1], t.term_bg, 0.35),
            NamedColor::DimGreen => Theme::dim_color(t.ansi[2], t.term_bg, 0.35),
            NamedColor::DimYellow => Theme::dim_color(t.ansi[3], t.term_bg, 0.35),
            NamedColor::DimBlue => Theme::dim_color(t.ansi[4], t.term_bg, 0.35),
            NamedColor::DimMagenta => Theme::dim_color(t.ansi[5], t.term_bg, 0.35),
            NamedColor::DimCyan => Theme::dim_color(t.ansi[6], t.term_bg, 0.35),
            NamedColor::DimWhite => Theme::dim_color(t.ansi[7], t.term_bg, 0.35),
        },
    }
}

pub fn grid_dimensions(
    card: Rect,
    padding: PanePadding,
    cell_w: f32,
    line_h: f32,
) -> (usize, usize) {
    let (pad_x, pad_y) = padding.xy();
    let inner_w = (card.w - pad_x * 2.0).max(cell_w * 10.0);
    let inner_h = (card.h - PANE_HEADER_H - pad_y * 2.0).max(line_h * 4.0);
    let cols = (inner_w / cell_w).floor().max(10.0) as usize;
    let rows = (inner_h / line_h).floor().max(4.0) as usize;
    (cols, rows)
}

pub fn share_from_pointer(divider: DividerHit, x: f32, y: f32) -> f32 {
    match divider.axis {
        Axis::Horizontal => {
            ((x - divider.container.x) / divider.container.w.max(1.0)).clamp(0.15, 0.85)
        }
        Axis::Vertical => {
            ((y - divider.container.y) / divider.container.h.max(1.0)).clamp(0.15, 0.85)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::optical_center_from_metrics;

    #[test]
    fn optical_center_avoids_linux_cjk_ascender_drop() {
        // Linux Noto Sans CJK 13px has inflated ascender (~15.08) vs descent (~3.74),
        // which pushed `(ascent - descent) / 2` to 5.67 (2px too low next to 20x20 icons).
        let optical = optical_center_from_metrics(7.0, 9.53, 15.08, 3.74);
        let dy_on_32px_row = (16.0 + optical + 0.5).floor();
        assert_eq!(dy_on_32px_row, 20.0);

        // Fallback when x_height is unavailable uses cap_height / 2 (matching CPUI).
        assert!((optical_center_from_metrics(0.0, 9.4, 14.0, 3.0) - 4.7).abs() < 1e-4);
    }
}
