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

use crate::config::{Config, UpdateMode};
use crate::panes::{Axis, DividerHit, PaneId};
use crate::pty::PtyPane;
use crate::theme::{MERINO_DARK, MERINO_LIGHT, Theme, ThemeMode, rgb, rgba};
use crate::updater::{CURRENT_VERSION, UpdateState};
use crate::workspace::Workspace;

/// `huacnlee/nex` `tokens.ts`: `paneInset = 8`, `radius.pane = 8`, `paneHeader = 32`.
pub const OUTER_GAP: f32 = 8.0;
pub const CARD_RADIUS: f32 = 8.0;
pub const PANE_HEADER_H: f32 = 32.0;
pub const TOP_BAR_H: f32 = 42.0;
pub const TERM_PAD_X: f32 = 12.0;
pub const TERM_PAD_Y: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Themes,
    Terminal,
    Shortcuts,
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
    ToggleSidebar,
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    MoveTabUp(usize),
    MoveTabDown(usize),
    ToggleTheme,
    ToggleSettings,
    PaneBody(PaneId),
    PaneSplitRight(PaneId),
    PaneSplitDown(PaneId),
    PaneZoom(PaneId),
    PaneClose(PaneId),
    PaneCopy(PaneId),
    PanePaste(PaneId),
    PaneClear(PaneId),
    ContextDismiss,
    SettingsClose,
    SettingsNoop,
    SettingsNav(SettingsPage),
    SettingsTheme(ThemeMode),
    SettingsFontSmaller,
    SettingsFontLarger,
    SettingsToggleBlink,
    SettingsToggleSidebarDefault,
    SettingsUpdateMode(UpdateMode),
    SettingsUpdateAction,
}

#[derive(Debug, Default)]
pub struct HitMap {
    pub items: Vec<(Rect, HitAction)>,
    pub tab_rows: Vec<(usize, Rect)>,
    pub panes: Vec<(PaneId, Rect, Rect)>, // (id, card_rect, grid_rect)
    pub dividers: Vec<DividerHit>,
    pub workspace_area: Rect,
    pub active_cursor_rect: Option<Rect>,
    pub cell_w: f32,
    pub line_h: f32,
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
}

pub fn rect_contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

pub struct RenderState<'a> {
    pub workspace: &'a Workspace,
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
    pub context_menu: Option<&'a ContextMenu>,
    pub window_focused: bool,
}

pub fn compute_cell_metrics(frame: &Frame<'_>, font_size: f32) -> (f32, f32, f32) {
    let m = frame.metrics(Font::mono(font_size));
    let cell_w = m.on_pixel_grid(frame.scale()).cell.max(6.0);
    let line_h = (m.ascent + m.descent).ceil() + 1.0;
    let baseline_off = m.ascent.ceil();
    (cell_w, line_h, baseline_off)
}

pub fn draw_window(frame: &mut Frame<'_>, state: &RenderState<'_>) -> HitMap {
    let bounds = frame.bounds();
    let t = state.theme;
    let mut hits = HitMap::default();

    let (cell_w, line_h, baseline_off) = compute_cell_metrics(frame, state.config.font_size);
    hits.cell_w = cell_w;
    hits.line_h = line_h;

    // Unified Rex chrome ground (sidebar + outer pane gutter share one surface, no hard divider).
    frame.rect(bounds, t.sidebar);

    let sidebar_w = if state.config.sidebar_visible {
        state.config.sidebar_width
    } else {
        0.0
    };

    if state.config.sidebar_visible {
        let sidebar_rect = Rect::new(0.0, 0.0, sidebar_w, bounds.h);
        draw_sidebar(frame, state, sidebar_rect, &mut hits);
    } else {
        let top_rect = Rect::new(0.0, 0.0, bounds.w, TOP_BAR_H);
        draw_collapsed_topbar(frame, state, top_rect, &mut hits);
    }

    // Comfortable pane area: `8px` gutter matching `huacnlee/nex` (`size.paneInset = 8`).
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

        let multi_pane = pane_rects.len() > 1;
        for (pane_id, card_rect) in pane_rects {
            let is_active = pane_id == tab.active_pane;
            let dim_inactive = multi_pane && !is_active;
            if let Some(pane) = state.workspace.panes.get(&pane_id) {
                let (grid_rect, cursor_rect) = draw_pane_card(
                    frame,
                    state,
                    pane,
                    card_rect,
                    is_active,
                    dim_inactive,
                    tab.zoomed == Some(pane_id),
                    multi_pane,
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

/// Rex left vertical sidebar (`huacnlee/nex` `Sidebar.tsx` + user's live Rex screenshot):
/// - Same ground as outer window, NO hard vertical divider line in Comfortable mode.
/// - Clean icon-only top bar (no title wordmark), subtle session label, single-line `30px`
///   full-capsule (`r=15`) tab rows with dark green-`>_` terminal badges.
/// - Quiet icon-only bottom bar with NO horizontal rule.
fn draw_sidebar(frame: &mut Frame<'_>, state: &RenderState<'_>, rect: Rect, hits: &mut HitMap) {
    let t = state.theme;

    // Top bar (40px): sidebar toggle on left, `+` new tab on right.
    let top_h = 40.0;
    let toggle_btn = Rect::new(rect.x + 10.0, rect.y + 7.0, 26.0, 26.0);
    let new_btn = Rect::new(rect.x + rect.w - 36.0, rect.y + 7.0, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        toggle_btn,
        Icon::Sidebar,
        false,
        hits,
        HitAction::ToggleSidebar,
    );
    draw_icon_button(frame, state, new_btn, Icon::Plus, false, hits, HitAction::NewTab);

    // Subtle host/session header (`NAME_HEIGHT = 28` in `Sidebar.tsx`).
    let session_y = rect.y + top_h + 2.0;
    let sec_font = Font::ui(11.5);
    let host_icon_r = Rect::new(rect.x + 12.0, session_y + 4.0, 14.0, 14.0);
    draw_icon(frame, Icon::Laptop, host_icon_r, t.text_tertiary);
    frame.text(
        sec_font.weight(FontWeight::MEDIUM),
        (rect.x + 31.0, session_y + 15.0),
        "Local",
        t.text_secondary,
        rect,
    );

    // Single-line `30px` full-capsule tab list (`ROW_STEP = 32`, `rounded-full` = `15px`).
    let footer_h = 40.0;
    let list_top = session_y + 28.0;
    let list_clip = Rect::new(
        rect.x,
        list_top,
        rect.w,
        (rect.h - list_top - footer_h).max(0.0),
    );
    let ui_13 = Font::ui(13.0);

    frame.within(list_clip, |frame| {
        let mut y = list_top;
        for (idx, tab) in state.workspace.tabs.iter().enumerate() {
            let row = Rect::new(rect.x + 8.0, y, rect.w - 16.0, 30.0);
            let active = idx == state.workspace.active_tab;
            let hovered = is_hovered(state.hover_pos, row);

            if active {
                draw_selected_pill(frame, row, t, list_clip);
            } else if hovered {
                frame.rounded(row, 15.0, t.hover);
            }

            // Signature Rex `20×20` dark rounded badge with green `>_`.
            let badge = Rect::new(row.x + 5.0, row.y + 5.0, 20.0, 20.0);
            draw_terminal_badge(frame, badge, t);

            let (title, cwd) = state.workspace.tab_header(tab);
            let show_close = hovered && state.workspace.tabs.len() > 1;
            let text_left = row.x + 31.0;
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
            let baseline = row.y + 19.5;
            frame.text(title_font, (text_left, baseline), &title, title_col, text_clip);
            let tw = frame.measure(title_font, &title);
            let cwd_x = text_left + tw + 6.0;
            if !cwd.is_empty() && cwd_x + 12.0 < text_right {
                let avail = text_right - cwd_x;
                let fitted = truncate_to_width(frame, ui_13, &cwd, avail);
                frame.text(ui_13, (cwd_x, baseline), &fitted, t.text_tertiary, text_clip);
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

            y += 32.0;
        }
    });

    // Bottom utility bar (`h=40`, NO divider line, matching Rex screenshot).
    let foot_y = rect.y + rect.h - footer_h;
    let settings_btn = Rect::new(rect.x + 10.0, foot_y + 7.0, 26.0, 26.0);
    let theme_btn = Rect::new(rect.x + rect.w - 36.0, foot_y + 7.0, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        settings_btn,
        Icon::SettingsCircle,
        state.settings_open,
        hits,
        HitAction::ToggleSettings,
    );
    draw_icon_button(
        frame,
        state,
        theme_btn,
        if t.is_dark { Icon::Sun } else { Icon::Moon },
        false,
        hits,
        HitAction::ToggleTheme,
    );

    // Subtle update pill ONLY when an update is actionable.
    let update_badge = match state.update_state {
        UpdateState::Available(_) => Some(("有更新", t.accent)),
        UpdateState::ReadyToRestart(_) => Some(("重启更新", t.success)),
        UpdateState::Downloading(_) => Some(("下载中", t.accent)),
        _ => None,
    };
    if let Some((label, color)) = update_badge {
        let badge_r = Rect::new(rect.x + 42.0, foot_y + 9.0, rect.w - 84.0, 22.0);
        frame.rounded(badge_r, 11.0, t.accent_dim);
        let f = Font::ui(11.0).weight(FontWeight::MEDIUM);
        let w = frame.measure(f, label);
        frame.text(
            f,
            (badge_r.x + (badge_r.w - w) * 0.5, badge_r.y + 15.0),
            label,
            color,
            badge_r,
        );
        hits.items.push((badge_r, HitAction::ToggleSettings));
    }
}

/// Collapsed horizontal tab toolbar (`huacnlee/nex` `Toolbar.tsx`: `30px` full-capsule tabs,
/// hairline vertical dividers between plain tabs, seamless ground with no bottom rule).
fn draw_collapsed_topbar(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let toggle_btn = Rect::new(10.0, 8.0, 26.0, 26.0);
    draw_icon_button(
        frame,
        state,
        toggle_btn,
        Icon::Sidebar,
        false,
        hits,
        HitAction::ToggleSidebar,
    );

    let mut x = 44.0;
    let right_reserved = 104.0;
    let ui_13 = Font::ui(13.0);
    let hovered_idx = state.hover_pos.and_then(|(hx, hy)| {
        let mut cx = 44.0;
        for (i, tab) in state.workspace.tabs.iter().enumerate() {
            let (title, cwd) = state.workspace.tab_header(tab);
            let label = format!("{title} {cwd}");
            let pw = (frame.measure(ui_13, &label) + 46.0).clamp(110.0, 220.0);
            let r = Rect::new(cx, 6.0, pw, 30.0);
            if rect_contains(r, hx, hy) {
                return Some(i);
            }
            cx += pw + 4.0;
        }
        None
    });

    for (idx, tab) in state.workspace.tabs.iter().enumerate() {
        let (title, cwd) = state.workspace.tab_header(tab);
        let label = format!("{title} {cwd}");
        let pill_w = (frame.measure(ui_13, &label) + 46.0).clamp(110.0, 220.0);
        if x + pill_w > rect.w - right_reserved {
            break;
        }
        let pill = Rect::new(x, 6.0, pill_w, 30.0);
        let active = idx == state.workspace.active_tab;
        let hovered = hovered_idx == Some(idx);

        if active {
            draw_selected_pill(frame, pill, t, rect);
        } else if hovered {
            frame.rounded(pill, 15.0, t.hover);
        }

        let badge = Rect::new(pill.x + 5.0, pill.y + 5.0, 20.0, 20.0);
        draw_terminal_badge(frame, badge, t);

        let text_left = pill.x + 31.0;
        let text_clip = Rect::new(text_left, pill.y, (pill.w - 40.0).max(10.0), pill.h);
        let f = if active {
            ui_13.weight(FontWeight::MEDIUM)
        } else {
            ui_13
        };
        let baseline = pill.y + 19.5;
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
        if !cwd.is_empty() && tw + 14.0 < text_clip.w {
            frame.text(
                ui_13,
                (text_left + tw + 6.0, baseline),
                &cwd,
                t.text_tertiary,
                text_clip,
            );
        }

        // Hairline divider between two plain tabs (`Toolbar.tsx:148`).
        let next_plain = idx + 1 < state.workspace.tabs.len()
            && state.workspace.active_tab != idx + 1
            && hovered_idx != Some(idx + 1);
        if !active && !hovered && next_plain {
            let div_col = if t.is_dark {
                rgba(230, 237, 243, 38)
            } else {
                rgba(31, 35, 40, 36)
            };
            frame.rect(Rect::new(pill.x + pill.w + 2.0, pill.y + 7.0, 1.0, 16.0), div_col);
        }

        hits.tab_rows.push((idx, pill));
        hits.items.push((pill, HitAction::SelectTab(idx)));
        x += pill_w + 4.0;
    }

    let new_btn = Rect::new(rect.w - 94.0, 8.0, 26.0, 26.0);
    let theme_btn = Rect::new(rect.w - 64.0, 8.0, 26.0, 26.0);
    let settings_btn = Rect::new(rect.w - 34.0, 8.0, 26.0, 26.0);
    draw_icon_button(frame, state, new_btn, Icon::Plus, false, hits, HitAction::NewTab);
    draw_icon_button(
        frame,
        state,
        theme_btn,
        if t.is_dark { Icon::Sun } else { Icon::Moon },
        false,
        hits,
        HitAction::ToggleTheme,
    );
    draw_icon_button(
        frame,
        state,
        settings_btn,
        Icon::SettingsCircle,
        state.settings_open,
        hits,
        HitAction::ToggleSettings,
    );
}

/// Rex's layered selected tab capsule (`selectedGlass()` in `tokens.ts`).
fn draw_selected_pill(frame: &mut Frame<'_>, rect: Rect, t: &Theme, clip: Rect) {
    let r = rect.h * 0.5;
    if t.is_dark {
        frame.rounded(rect, r, rgba(255, 255, 255, 26));
        frame.stroke_rounded(rect, r, StrokeStyle::new(1.0), rgba(255, 255, 255, 44), clip);
    } else {
        frame.rounded(rect, r, rgb(255, 255, 255));
        frame.stroke_rounded(rect, r, StrokeStyle::new(1.0), rgba(0, 0, 0, 22), clip);
    }
}

/// Signature Rex dark rounded `>_` terminal icon tile (`#3fb950` emerald glyph).
fn draw_terminal_badge(frame: &mut Frame<'_>, rect: Rect, t: &Theme) {
    let tile_bg = if t.is_dark {
        rgb(28, 32, 39)
    } else {
        rgb(34, 39, 46)
    };
    let tile_rim = if t.is_dark {
        rgba(255, 255, 255, 30)
    } else {
        rgba(0, 0, 0, 35)
    };
    frame.rounded(rect, 5.0, tile_bg);
    frame.stroke_rounded(rect, 5.0, StrokeStyle::new(1.0), tile_rim, rect);
    draw_icon(frame, Icon::Terminal, rect, rgb(63, 185, 80));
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

    // Subtle glass-rim edge (`paneGlassEdge` in `tokens.ts`).
    let rim_col = if t.is_dark {
        if is_active {
            rgba(255, 255, 255, 34)
        } else {
            rgba(255, 255, 255, 19)
        }
    } else if is_active {
        rgba(0, 0, 0, 32)
    } else {
        rgba(0, 0, 0, 20)
    };

    // Rounded Rex card — header and terminal share ONE seamless surface (NO divider rule!).
    frame.rounded(card, CARD_RADIUS, card_bg);
    frame.stroke_rounded(card, CARD_RADIUS, StrokeStyle::new(1.0), rim_col, card);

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
    let controls_w = if show_controls { 108.0 } else { 12.0 };
    let text_left = header.x + 31.0;
    let text_clip = Rect::new(
        text_left,
        header.y,
        (header.w - 31.0 - controls_w).max(20.0),
        header.h,
    );
    let title_font = Font::ui(13.0).weight(FontWeight::MEDIUM);
    let cwd_font = Font::ui(13.0);
    let title = pane.display_title();
    let cwd = pane.display_cwd();
    let title_w = frame.measure(title_font, title);
    let baseline = header.y + 20.5;
    frame.text(title_font, (text_left, baseline), title, title_col, text_clip);
    frame.text(
        cwd_font,
        (text_left + title_w + 6.0, baseline),
        &cwd,
        cwd_col,
        text_clip,
    );

    // Register card body BEFORE header buttons so buttons win hit-testing.
    hits.items.push((card, HitAction::PaneBody(pane.id)));

    // `Panes.tsx:274`: 24px buttons placed 24px apart (0px gap) on focused/hovered pane.
    if show_controls && card.w > 180.0 {
        let mut bx = header.x + header.w - 30.0;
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

    let grid = Rect::new(
        card.x + TERM_PAD_X,
        card.y + PANE_HEADER_H + TERM_PAD_Y,
        (card.w - TERM_PAD_X * 2.0).max(cell_w),
        (card.h - PANE_HEADER_H - TERM_PAD_Y * 2.0).max(line_h),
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
    );

    (grid, cursor_rect)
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
) -> Option<Rect> {
    let t = state.theme;
    let base_font = Font::mono(state.config.font_size);
    // `Panes.tsx:148`: subtle 0.20 inactive content dim (never washed out).
    let dim_factor = if dim_inactive { 0.22 } else { 0.0 };

    let term = pane.term.lock();
    let content = term.renderable_content();
    let display_offset = content.display_offset as i32;
    let selection = content.selection;
    let cursor = content.cursor;
    let screen_lines = term.screen_lines();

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

            let x = grid.x + col as f32 * cell_w;
            let y = grid.y + row as f32 * line_h;
            let wide = flags.contains(CellFlags::WIDE_CHAR);
            let span_cells = if wide { 2 } else { 1 };
            let span_w = cell_w * span_cells as f32;

            if is_selected {
                flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                frame.rect(Rect::new(x, y, span_w, line_h), t.tt_selection_bg);
            } else if !bg_is_default {
                flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                frame.rect(Rect::new(x, y, span_w, line_h), bg);
            }

            let c = cell.c;
            let mut cell_font = base_font;
            if flags.contains(CellFlags::BOLD) {
                cell_font = cell_font.weight(FontWeight::BOLD);
            }
            if flags.contains(CellFlags::ITALIC) {
                cell_font = cell_font.italic();
            }

            if !flags.contains(CellFlags::HIDDEN) && c != '\0' {
                if !wide && c.is_ascii() && !c.is_ascii_control() {
                    let contiguous = !ascii_buf.is_empty()
                        && row == run_row
                        && col == run_start_col + ascii_buf.len()
                        && fg == run_fg
                        && cell_font == run_font;
                    if !contiguous {
                        flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                        run_row = row;
                        run_start_col = col;
                        run_fg = fg;
                        run_font = cell_font;
                    }
                    ascii_buf.push(c);
                } else {
                    flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                    if c != ' ' {
                        let span = if wide {
                            CellSpan::new(2)
                        } else {
                            CellSpan::new(1).with_spare(1)
                        };
                        frame.cell_char_in(
                            cell_font,
                            (x, y + baseline_off),
                            cell_w,
                            span,
                            c,
                            fg,
                            grid,
                        );
                    }
                }
            } else {
                flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
            }

            if flags.contains(CellFlags::UNDERLINE) {
                flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                frame.rect(Rect::new(x, y + baseline_off + 2.0, span_w, 1.0), fg);
            }
            if flags.contains(CellFlags::STRIKEOUT) {
                flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);
                frame.rect(Rect::new(x, y + line_h * 0.5, span_w, 1.0), fg);
            }
        }
        flush_run(frame, &mut ascii_buf, run_row, run_start_col, run_font, run_fg);

        // Cursor: active bar cursor + hollow outline on unfocused split panes (matching Rex screenshot!).
        let cursor_row = cursor.point.line.0 + display_offset;
        let cursor_col = cursor.point.column.0;
        let cursor_rect = if cursor_row >= 0 && (cursor_row as usize) < screen_lines {
            let cx = grid.x + cursor_col as f32 * cell_w;
            let cy = grid.y + cursor_row as f32 * line_h;
            let r = Rect::new(cx, cy, cell_w, line_h);
            if cursor.shape != CursorShape::Hidden {
                if !is_active {
                    // Inactive pane shows quiet hollow outline cursor (seen in user's Rex screenshot!).
                    frame.stroke_rounded(
                        Rect::new(cx + 0.5, cy + 1.0, (cell_w - 1.0).max(4.0), (line_h - 2.0).max(4.0)),
                        1.5,
                        StrokeStyle::new(1.0),
                        t.tt_cursor.alpha(0.65),
                        grid,
                    );
                } else if state.cursor_visible {
                    let col = if state.window_focused {
                        t.tt_cursor
                    } else {
                        t.text_tertiary
                    };
                    match cursor.shape {
                        CursorShape::Beam => {
                            frame.rounded(
                                Rect::new(cx, cy + 1.0, 2.0, (line_h - 2.0).max(4.0)),
                                1.0,
                                col,
                            );
                        }
                        CursorShape::Underline => {
                            frame.rect(Rect::new(cx, cy + line_h - 2.0, cell_w, 2.0), col);
                        }
                        CursorShape::HollowBlock => {
                            frame.stroke_rounded(
                                Rect::new(cx, cy + 1.0, cell_w, line_h - 2.0),
                                2.0,
                                StrokeStyle::new(1.0),
                                col,
                                grid,
                            );
                        }
                        CursorShape::Block => {
                            frame.rounded(
                                Rect::new(cx, cy + 1.0, cell_w, line_h - 2.0),
                                2.0,
                                col.alpha(0.72),
                            );
                        }
                        CursorShape::Hidden => {}
                    }
                }
            }

            // Inline Fcitx IME preedit composition overlay right at cursor.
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
                let caret_prefix = &state.preedit[..state.preedit_caret.min(state.preedit.len())];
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
            let f = Font::ui(11.0).weight(FontWeight::MEDIUM);
            let w = frame.measure(f, &msg) + 14.0;
            let pill = Rect::new(grid.x + grid.w - w - 4.0, grid.y + 4.0, w, 20.0);
            frame.rounded(pill, 10.0, t.raised);
            frame.stroke_rounded(pill, 10.0, StrokeStyle::new(1.0), t.border, grid);
            frame.text(
                f,
                (pill.x + 7.0, pill.y + 14.0),
                &msg,
                t.text_secondary,
                pill,
            );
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
                    label: "清屏",
                    shortcut: "",
                    action: HitAction::PaneClear(pane_id),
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
    let my = menu.y.min((bounds.h - menu_h - 8.0).max(8.0)).max(8.0);
    let panel = Rect::new(mx, my, menu_w, menu_h);

    // Subtle soft ambient shadow + crisp glass-menu card.
    frame.rounded(
        Rect::new(panel.x - 1.0, panel.y + 4.0, panel.w + 2.0, panel.h + 2.0),
        13.0,
        rgba(0, 0, 0, if t.is_dark { 82 } else { 30 }),
    );
    let panel_bg = if t.is_dark {
        rgb(34, 38, 46)
    } else {
        rgb(255, 255, 255)
    };
    let panel_rim = if t.is_dark {
        rgba(255, 255, 255, 42)
    } else {
        rgba(0, 0, 0, 32)
    };
    frame.rounded(panel, 12.0, panel_bg);
    frame.stroke_rounded(panel, 12.0, StrokeStyle::new(1.0), panel_rim, bounds);
    hits.items.push((panel, HitAction::SettingsNoop));

    let label_f = Font::ui(13.0);
    let key_f = Font::ui(11.5);
    let mut y = panel.y + pad;
    for entry in entries {
        match entry {
            Entry::Sep => {
                let sep_col = if t.is_dark {
                    rgba(255, 255, 255, 24)
                } else {
                    rgba(0, 0, 0, 20)
                };
                frame.rect(Rect::new(panel.x + 12.0, y + 4.0, panel.w - 24.0, 1.0), sep_col);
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
                    let hover_bg = if t.is_dark {
                        rgba(255, 255, 255, 24)
                    } else {
                        rgba(0, 0, 0, 15)
                    };
                    frame.rounded(r, 6.0, hover_bg);
                }
                let text_col = if disabled { t.text_tertiary } else { t.text };
                let baseline = r.y + 18.5;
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

    let mw = 680.0_f32.min(bounds.w - 40.0);
    let mh = 468.0_f32.min(bounds.h - 40.0);
    let modal = Rect::new(
        ((bounds.w - mw) * 0.5).round(),
        ((bounds.h - mh) * 0.5).round(),
        mw,
        mh,
    );

    // Subtle lift shadow + modal window container (`radius = 14`).
    frame.rounded(
        Rect::new(modal.x - 2.0, modal.y + 8.0, modal.w + 4.0, modal.h + 4.0),
        16.0,
        rgba(0, 0, 0, if t.is_dark { 96 } else { 36 }),
    );
    let detail_bg = if t.is_dark { rgb(17, 19, 24) } else { rgb(246, 247, 249) };
    let nav_bg = if t.is_dark { rgb(22, 25, 31) } else { rgb(236, 238, 242) };
    let modal_rim = if t.is_dark {
        rgba(255, 255, 255, 36)
    } else {
        rgba(0, 0, 0, 28)
    };
    frame.rounded(modal, 14.0, detail_bg);
    hits.items.push((modal, HitAction::SettingsNoop));

    // Left navigation rail (`176px`, clipped cleanly to left rounded corners).
    let nav_w = 176.0;
    let nav_rect = Rect::new(modal.x, modal.y, nav_w, modal.h);
    frame.rect_clipped(nav_rect, [14.0, 0.0, 0.0, 14.0], nav_bg, modal);
    frame.rect(Rect::new(modal.x + nav_w, modal.y, 1.0, modal.h), t.border);

    let nav_title_f = Font::ui(13.0).weight(FontWeight::SEMIBOLD);
    frame.text(
        nav_title_f,
        (nav_rect.x + 16.0, nav_rect.y + 30.0),
        "设置",
        t.text_secondary,
        nav_rect,
    );

    let nav_items: &[(SettingsPage, &str, Icon, Color)] = &[
        (SettingsPage::General, "通用", Icon::Gear, rgb(110, 118, 129)),
        (SettingsPage::Themes, "主题", Icon::Palette, rgb(52, 133, 250)),
        (SettingsPage::Terminal, "终端", Icon::Terminal, rgb(63, 185, 80)),
        (SettingsPage::Shortcuts, "快捷键", Icon::Command, rgb(188, 140, 255)),
    ];

    let mut ny = nav_rect.y + 52.0;
    let nav_f = Font::ui(13.0);
    for &(page, label, icon, tone) in nav_items {
        let row = Rect::new(nav_rect.x + 10.0, ny, nav_w - 20.0, 32.0);
        let selected = state.settings_page == page;
        let hovered = is_hovered(state.hover_pos, row);
        if selected {
            frame.rounded(row, 8.0, t.selected);
            frame.stroke_rounded(row, 8.0, StrokeStyle::new(1.0), t.border, nav_rect);
        } else if hovered {
            frame.rounded(row, 8.0, t.hover);
        }

        // Colored rounded category icon tile (matching Rex Settings sidebar!).
        let tile = Rect::new(row.x + 6.0, row.y + 6.0, 20.0, 20.0);
        frame.rounded(tile, 5.0, tone.alpha(0.20));
        draw_icon(frame, icon, tile, tone);

        let f = if selected {
            nav_f.weight(FontWeight::SEMIBOLD)
        } else {
            nav_f
        };
        frame.text(
            f,
            (row.x + 34.0, row.y + 20.5),
            label,
            if selected { t.text } else { t.text_secondary },
            row,
        );
        hits.items.push((row, HitAction::SettingsNav(page)));
        ny += 36.0;
    }

    // Bottom version footnote inside nav rail.
    let foot_f = Font::ui(11.0);
    let ver_note = format!("Forge v{CURRENT_VERSION}");
    frame.text(
        foot_f,
        (nav_rect.x + 16.0, nav_rect.y + nav_rect.h - 16.0),
        &ver_note,
        t.text_tertiary,
        nav_rect,
    );

    // Right detail area.
    let content = Rect::new(modal.x + nav_w + 1.0, modal.y, modal.w - nav_w - 1.0, modal.h);
    let page_title = match state.settings_page {
        SettingsPage::General => "通用",
        SettingsPage::Themes => "主题",
        SettingsPage::Terminal => "终端",
        SettingsPage::Shortcuts => "快捷键",
    };
    frame.text(
        Font::ui(15.0).weight(FontWeight::BOLD),
        (content.x + 24.0, content.y + 32.0),
        page_title,
        t.text,
        content,
    );
    let close_r = Rect::new(content.x + content.w - 38.0, content.y + 13.0, 26.0, 26.0);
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
        content.y + 54.0,
        content.w - 48.0,
        content.h - 70.0,
    );

    match state.settings_page {
        SettingsPage::General => draw_settings_general(frame, state, body, hits),
        SettingsPage::Themes => draw_settings_themes(frame, state, body, hits),
        SettingsPage::Terminal => draw_settings_terminal(frame, state, body, hits),
        SettingsPage::Shortcuts => draw_settings_shortcuts(frame, state, body),
    }

    // Outer modal rim drawn last so it crisply frames both columns.
    frame.stroke_rounded(modal, 14.0, StrokeStyle::new(1.0), modal_rim, bounds);
}

fn draw_settings_card(frame: &mut Frame<'_>, rect: Rect, t: &Theme) {
    let bg = if t.is_dark { rgb(24, 27, 33) } else { rgb(255, 255, 255) };
    frame.rounded(rect, 10.0, bg);
    frame.stroke_rounded(rect, 10.0, StrokeStyle::new(1.0), t.border, rect);
}

fn draw_settings_general(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let label_f = Font::ui(13.0);
    let sub_f = Font::ui(11.5);

    // Section 1: Updates card
    frame.text(sec_f, (body.x + 2.0, body.y + 12.0), "软件更新", t.text_secondary, body);
    let card1 = Rect::new(body.x, body.y + 22.0, body.w, 100.0);
    draw_settings_card(frame, card1, t);

    // Row 1: Version + Check/Download/Restart button
    let r1 = Rect::new(card1.x, card1.y, card1.w, 50.0);
    frame.text(label_f, (r1.x + 14.0, r1.y + 23.0), &format!("Forge v{CURRENT_VERSION}"), t.text, r1);
    let status_sub = match state.update_state {
        UpdateState::Idle => "从 GitHub Releases 检查更新",
        UpdateState::Checking => "正在连接 GitHub…",
        UpdateState::UpToDate => "当前已是最新版本",
        UpdateState::Available(_) => "发现新版本，可立即下载升级",
        UpdateState::Downloading(_) => "正在下载并校验 SHA-256…",
        UpdateState::ReadyToRestart(_) => "新版本已就绪，点击重启应用",
        UpdateState::Error(err) => err.as_str(),
    };
    let status_col = if matches!(state.update_state, UpdateState::Error(_)) {
        t.danger
    } else {
        t.text_tertiary
    };
    frame.text(sub_f, (r1.x + 14.0, r1.y + 39.0), status_sub, status_col, r1);

    let (btn_label, btn_accent) = match state.update_state {
        UpdateState::Idle | UpdateState::UpToDate => ("检查更新".to_string(), false),
        UpdateState::Checking => ("检查中…".to_string(), false),
        UpdateState::Available(info) => (format!("更新 v{}", info.version), true),
        UpdateState::Downloading(v) => (format!("下载 v{v}…"), false),
        UpdateState::ReadyToRestart(v) => (format!("重启 v{v}"), true),
        UpdateState::Error(_) => ("重试".to_string(), false),
    };
    let bw = (frame.measure(Font::ui(12.0), &btn_label) + 22.0).clamp(76.0, 140.0);
    let btn_r = Rect::new(r1.x + r1.w - bw - 14.0, r1.y + 12.0, bw, 26.0);
    draw_action_pill(frame, state, btn_r, &btn_label, btn_accent, hits, HitAction::SettingsUpdateAction);

    // Inset hairline divider
    frame.rect(Rect::new(card1.x + 14.0, card1.y + 50.0, card1.w - 28.0, 1.0), t.border);

    // Row 2: Update mode segmented capsule
    let r2 = Rect::new(card1.x, card1.y + 50.0, card1.w, 50.0);
    frame.text(label_f, (r2.x + 14.0, r2.y + 29.0), "更新策略", t.text, r2);
    let seg_r = Rect::new(r2.x + r2.w - 166.0, r2.y + 11.0, 152.0, 28.0);
    draw_segmented_pair(
        frame,
        state,
        seg_r,
        "手动确认",
        if state.supports_silent_auto { "自动静默" } else { "RPM 手动" },
        state.config.update_mode == UpdateMode::Prompt || !state.supports_silent_auto,
        hits,
        HitAction::SettingsUpdateMode(UpdateMode::Prompt),
        HitAction::SettingsUpdateMode(UpdateMode::Auto),
    );

    // Section 2: Interface & Config card
    let y2 = card1.y + card1.h + 22.0;
    frame.text(sec_f, (body.x + 2.0, y2 + 12.0), "窗口与配置", t.text_secondary, body);
    let card2 = Rect::new(body.x, y2 + 22.0, body.w, 92.0);
    draw_settings_card(frame, card2, t);

    let r3 = Rect::new(card2.x, card2.y, card2.w, 46.0);
    frame.text(label_f, (r3.x + 14.0, r3.y + 27.5), "显示左侧垂直标签栏", t.text, r3);
    draw_toggle_switch(
        frame,
        Rect::new(r3.x + r3.w - 50.0, r3.y + 13.0, 36.0, 20.0),
        state.config.sidebar_visible,
        t,
        hits,
        HitAction::SettingsToggleSidebarDefault,
    );

    frame.rect(Rect::new(card2.x + 14.0, card2.y + 46.0, card2.w - 28.0, 1.0), t.border);

    let r4 = Rect::new(card2.x, card2.y + 46.0, card2.w, 46.0);
    frame.text(label_f, (r4.x + 14.0, r4.y + 27.5), "配置文件", t.text, r4);
    let path_txt = "~/.config/forge/config.toml";
    let pw = frame.measure(Font::mono(11.5), path_txt);
    frame.text(
        Font::mono(11.5),
        (r4.x + r4.w - 14.0 - pw, r4.y + 27.0),
        path_txt,
        t.text_tertiary,
        r4,
    );
}

/// Visual Theme tiles directly modeled after Rex's Settings ▸ Themes screenshot (`media_1798630603894`)
/// and `huacnlee/nex` `ThemesPage.tsx`.
fn draw_settings_themes(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(12.0).weight(FontWeight::SEMIBOLD);

    frame.text(sec_f, (body.x + 2.0, body.y + 12.0), "内置外观主题", t.text_secondary, body);
    let card = Rect::new(body.x, body.y + 22.0, body.w, 152.0);
    draw_settings_card(frame, card, t);

    let tile_w = 152.0;
    let tile_h = 92.0;
    let light_rect = Rect::new(card.x + 18.0, card.y + 20.0, tile_w, tile_h);
    let dark_rect = Rect::new(card.x + 18.0 + tile_w + 18.0, card.y + 20.0, tile_w, tile_h);

    draw_theme_tile(
        frame,
        light_rect,
        &MERINO_LIGHT,
        "Merino Light",
        state.config.theme == ThemeMode::Light,
        t,
        hits,
        HitAction::SettingsTheme(ThemeMode::Light),
    );
    draw_theme_tile(
        frame,
        dark_rect,
        &MERINO_DARK,
        "Merino Dark",
        state.config.theme == ThemeMode::Dark,
        t,
        hits,
        HitAction::SettingsTheme(ThemeMode::Dark),
    );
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
    // Miniature Rex theme art (`Aa`, `~/`, cursor bar, 7 ANSI palette dots).
    frame.rounded(rect, 10.0, preview.term_bg);
    if selected {
        let ring = Rect::new(rect.x - 2.0, rect.y - 2.0, rect.w + 4.0, rect.h + 4.0);
        frame.stroke_rounded(ring, 12.0, StrokeStyle::new(2.0), ui_theme.accent_solid, ring);
    } else {
        frame.stroke_rounded(rect, 10.0, StrokeStyle::new(1.0), ui_theme.border_strong, rect);
    }

    // `Aa`
    frame.text(
        Font::ui(20.0).weight(FontWeight::SEMIBOLD),
        (rect.x + 14.0, rect.y + 40.0),
        "Aa",
        preview.tt_fg,
        rect,
    );
    // `~/` pill badge
    let badge = Rect::new(rect.x + 56.0, rect.y + 20.0, 34.0, 24.0);
    frame.rounded(badge, 5.0, preview.tt_fg);
    frame.text(
        Font::mono(12.0).weight(FontWeight::BOLD),
        (badge.x + 8.0, badge.y + 16.5),
        "~/",
        preview.term_bg,
        badge,
    );
    // Cursor pill
    frame.rounded(Rect::new(rect.x + 98.0, rect.y + 20.0, 12.0, 24.0), 4.0, preview.tt_cursor);

    // 7 ANSI palette dots along bottom row
    let mut dx = rect.x + 14.0;
    let dy = rect.y + 62.0;
    for idx in [0usize, 1, 2, 3, 4, 5, 6] {
        frame.rounded(Rect::new(dx, dy, 14.0, 14.0), 7.0, preview.ansi[idx]);
        dx += 17.5;
    }

    // Caption below tile
    let cap_f = Font::ui(12.0).weight(if selected {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    });
    let cw = frame.measure(cap_f, name);
    frame.text(
        cap_f,
        (rect.x + (rect.w - cw) * 0.5, rect.y + rect.h + 20.0),
        name,
        if selected {
            ui_theme.text
        } else {
            ui_theme.text_secondary
        },
        Rect::new(rect.x - 10.0, rect.y, rect.w + 20.0, rect.h + 30.0),
    );

    hits.items.push((
        Rect::new(rect.x, rect.y, rect.w, rect.h + 26.0),
        action,
    ));
}

fn draw_settings_terminal(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    body: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    let sec_f = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let label_f = Font::ui(13.0);
    let sub_f = Font::ui(11.5);

    frame.text(sec_f, (body.x + 2.0, body.y + 12.0), "字体与光标", t.text_secondary, body);
    let card = Rect::new(body.x, body.y + 22.0, body.w, 144.0);
    draw_settings_card(frame, card, t);

    // Row 1: Font family info
    let r1 = Rect::new(card.x, card.y, card.w, 52.0);
    frame.text(label_f, (r1.x + 14.0, r1.y + 23.0), "终端字体", t.text, r1);
    let font_desc = if state.config.font_family.is_empty() {
        "内置 JetBrains Mono + Symbols Nerd Font（中文走系统回退）"
    } else {
        state.config.font_family.as_str()
    };
    frame.text(sub_f, (r1.x + 14.0, r1.y + 39.5), font_desc, t.text_tertiary, r1);
    frame.rect(Rect::new(card.x + 14.0, card.y + 52.0, card.w - 28.0, 1.0), t.border);

    // Row 2: Font size stepper
    let r2 = Rect::new(card.x, card.y + 52.0, card.w, 46.0);
    frame.text(label_f, (r2.x + 14.0, r2.y + 27.5), "字号", t.text, r2);
    let minus_r = Rect::new(r2.x + r2.w - 118.0, r2.y + 10.0, 26.0, 26.0);
    let plus_r = Rect::new(r2.x + r2.w - 40.0, r2.y + 10.0, 26.0, 26.0);
    draw_action_pill(frame, state, minus_r, "−", false, hits, HitAction::SettingsFontSmaller);
    let size_txt = format!("{} pt", state.config.font_size.round() as i32);
    let sw = frame.measure(label_f, &size_txt);
    let mid_x = (minus_r.x + minus_r.w + plus_r.x) * 0.5;
    frame.text(label_f, (mid_x - sw * 0.5, r2.y + 27.5), &size_txt, t.text, r2);
    draw_action_pill(frame, state, plus_r, "+", false, hits, HitAction::SettingsFontLarger);
    frame.rect(Rect::new(card.x + 14.0, card.y + 98.0, card.w - 28.0, 1.0), t.border);

    // Row 3: Cursor blink toggle (`36×20` pill switch)
    let r3 = Rect::new(card.x, card.y + 98.0, card.w, 46.0);
    frame.text(label_f, (r3.x + 14.0, r3.y + 27.5), "光标闪烁（750 ms）", t.text, r3);
    draw_toggle_switch(
        frame,
        Rect::new(r3.x + r3.w - 50.0, r3.y + 13.0, 36.0, 20.0),
        state.config.cursor_blink,
        t,
        hits,
        HitAction::SettingsToggleBlink,
    );
}

fn draw_settings_shortcuts(frame: &mut Frame<'_>, state: &RenderState<'_>, body: Rect) {
    let t = state.theme;
    let sec_f = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let label_f = Font::ui(12.5);
    let key_f = Font::mono(11.5);

    frame.text(sec_f, (body.x + 2.0, body.y + 12.0), "常用快捷键", t.text_secondary, body);
    let rows: &[(&str, &str)] = &[
        ("新建标签", "Ctrl+Shift+T"),
        ("向右 / 向下分屏", "Ctrl+Shift+D / E"),
        ("放大或还原分屏", "Ctrl+Shift+Z"),
        ("关闭当前分屏", "Ctrl+Shift+W"),
        ("折叠 / 展开左侧栏", "Ctrl+Shift+B"),
        ("切换相邻分屏", "Alt+方向键"),
        ("复制 / 粘贴", "Ctrl+Shift+C / V"),
        ("缩放 / 重置字号", "Ctrl+ = / - / 0"),
    ];
    let row_h = 38.0;
    let card = Rect::new(body.x, body.y + 22.0, body.w, rows.len() as f32 * row_h);
    draw_settings_card(frame, card, t);

    for (i, &(name, keys)) in rows.iter().enumerate() {
        let ry = card.y + i as f32 * row_h;
        if i > 0 {
            frame.rect(Rect::new(card.x + 14.0, ry, card.w - 28.0, 1.0), t.border);
        }
        frame.text(label_f, (card.x + 14.0, ry + 23.5), name, t.text, card);
        let kw = frame.measure(key_f, keys) + 14.0;
        let cap = Rect::new(card.x + card.w - 14.0 - kw, ry + 8.0, kw, 22.0);
        frame.rounded(cap, 6.0, t.sidebar);
        frame.stroke_rounded(cap, 6.0, StrokeStyle::new(1.0), t.border, card);
        frame.text(key_f, (cap.x + 7.0, cap.y + 15.0), keys, t.text_secondary, cap);
    }
}

/// Rex `36×20` capsule toggle switch with `16px` knob (`size.toggle` in `tokens.ts`).
fn draw_toggle_switch(
    frame: &mut Frame<'_>,
    rect: Rect,
    on: bool,
    t: &Theme,
    hits: &mut HitMap,
    action: HitAction,
) {
    let track = if on {
        t.accent_solid
    } else if t.is_dark {
        rgba(255, 255, 255, 36)
    } else {
        rgba(0, 0, 0, 38)
    };
    frame.rounded(rect, rect.h * 0.5, track);
    let knob = 16.0;
    let kx = if on {
        rect.x + rect.w - knob - 2.0
    } else {
        rect.x + 2.0
    };
    let ky = rect.y + (rect.h - knob) * 0.5;
    frame.rounded(Rect::new(kx, ky, knob, knob), knob * 0.5, rgb(255, 255, 255));
    hits.items.push((rect, action));
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented_pair(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    left_label: &str,
    right_label: &str,
    left_active: bool,
    hits: &mut HitMap,
    left_action: HitAction,
    right_action: HitAction,
) {
    let t = state.theme;
    let track_bg = if t.is_dark {
        rgba(255, 255, 255, 16)
    } else {
        rgba(0, 0, 0, 14)
    };
    frame.rounded(rect, rect.h * 0.5, track_bg);
    let half = (rect.w - 4.0) * 0.5;
    let lr = Rect::new(rect.x + 2.0, rect.y + 2.0, half, rect.h - 4.0);
    let rr = Rect::new(rect.x + 2.0 + half, rect.y + 2.0, half, rect.h - 4.0);

    for (r, label, active, action) in [
        (lr, left_label, left_active, left_action),
        (rr, right_label, !left_active, right_action),
    ] {
        if active {
            let pill_bg = if t.is_dark {
                rgba(255, 255, 255, 34)
            } else {
                rgb(255, 255, 255)
            };
            frame.rounded(r, r.h * 0.5, pill_bg);
        } else if is_hovered(state.hover_pos, r) {
            frame.rounded(r, r.h * 0.5, t.hover);
        }
        let f = Font::ui(12.0).weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        });
        let w = frame.measure(f, label);
        frame.text(
            f,
            (r.x + (r.w - w) * 0.5, r.y + 16.5),
            label,
            if active { t.text } else { t.text_secondary },
            r,
        );
        hits.items.push((r, action));
    }
}

fn draw_action_pill(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    label: &str,
    accent: bool,
    hits: &mut HitMap,
    action: HitAction,
) {
    let t = state.theme;
    let hovered = is_hovered(state.hover_pos, rect);
    let r = rect.h * 0.5;
    let bg = if accent {
        t.accent_solid
    } else if hovered {
        t.selected
    } else if t.is_dark {
        rgba(255, 255, 255, 16)
    } else {
        rgba(0, 0, 0, 12)
    };
    let fg = if accent { t.accent_on_solid } else { t.text };
    frame.rounded(rect, r, bg);
    if !accent {
        frame.stroke_rounded(rect, r, StrokeStyle::new(1.0), t.border, rect);
    }
    let f = Font::ui(12.0).weight(if accent {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    });
    let w = frame.measure(f, label);
    frame.text(f, (rect.x + (rect.w - w) * 0.5, rect.y + 17.5), label, fg, rect);
    hits.items.push((rect, action));
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Sidebar,
    Plus,
    Laptop,
    Terminal,
    SplitRight,
    SplitDown,
    Zoom,
    Close,
    SettingsCircle,
    Gear,
    Palette,
    Command,
    Sun,
    Moon,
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
            add_rect_path(&mut p, cx - 6.5, cy - 5.0, 13.0, 10.0);
            p.move_to(cx - 2.0, cy - 5.0).line_to(cx - 2.0, cy + 5.0);
        }
        Icon::Plus => {
            p.move_to(cx - 4.5, cy).line_to(cx + 4.5, cy);
            p.move_to(cx, cy - 4.5).line_to(cx, cy + 4.5);
        }
        Icon::Laptop => {
            add_rect_path(&mut p, cx - 5.0, cy - 4.0, 10.0, 6.5);
            p.move_to(cx - 6.5, cy + 4.0).line_to(cx + 6.5, cy + 4.0);
        }
        Icon::Terminal => {
            p.move_to(cx - 4.2, cy - 2.8)
                .line_to(cx - 1.2, cy)
                .line_to(cx - 4.2, cy + 2.8);
            p.move_to(cx + 0.5, cy + 2.8).line_to(cx + 4.2, cy + 2.8);
        }
        Icon::SplitRight => {
            add_rect_path(&mut p, cx - 5.5, cy - 4.5, 11.0, 9.0);
            p.move_to(cx, cy - 4.5).line_to(cx, cy + 4.5);
        }
        Icon::SplitDown => {
            add_rect_path(&mut p, cx - 5.5, cy - 4.5, 11.0, 9.0);
            p.move_to(cx - 5.5, cy).line_to(cx + 5.5, cy);
        }
        Icon::Zoom => {
            p.move_to(cx - 4.2, cy - 1.2)
                .line_to(cx - 4.2, cy - 4.2)
                .line_to(cx - 1.2, cy - 4.2);
            p.move_to(cx + 4.2, cy + 1.2)
                .line_to(cx + 4.2, cy + 4.2)
                .line_to(cx + 1.2, cy + 4.2);
            p.move_to(cx - 4.0, cy - 4.0).line_to(cx - 0.8, cy - 0.8);
            p.move_to(cx + 4.0, cy + 4.0).line_to(cx + 0.8, cy + 0.8);
        }
        Icon::Close => {
            p.move_to(cx - 3.6, cy - 3.6).line_to(cx + 3.6, cy + 3.6);
            p.move_to(cx + 3.6, cy - 3.6).line_to(cx - 3.6, cy + 3.6);
        }
        Icon::SettingsCircle => {
            // Rex's bottom-left circular 3-line menu icon (`media_1798630551963`).
            p.arc((cx, cy), 6.2, 0.0, std::f32::consts::TAU);
            p.move_to(cx - 3.0, cy - 2.2).line_to(cx + 3.0, cy - 2.2);
            p.move_to(cx - 3.0, cy).line_to(cx + 3.0, cy);
            p.move_to(cx - 3.0, cy + 2.2).line_to(cx + 3.0, cy + 2.2);
        }
        Icon::Gear => {
            p.arc((cx, cy), 2.5, 0.0, std::f32::consts::TAU);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let (s, c) = a.sin_cos();
                p.move_to(cx + c * 4.2, cy + s * 4.2)
                    .line_to(cx + c * 5.6, cy + s * 5.6);
            }
        }
        Icon::Palette => {
            p.arc((cx, cy), 5.0, 0.0, std::f32::consts::TAU);
            p.arc((cx - 1.6, cy - 1.4), 0.7, 0.0, std::f32::consts::TAU);
            p.arc((cx + 1.8, cy - 1.2), 0.7, 0.0, std::f32::consts::TAU);
            p.arc((cx - 1.4, cy + 1.6), 0.7, 0.0, std::f32::consts::TAU);
        }
        Icon::Command => {
            add_rect_path(&mut p, cx - 2.2, cy - 2.2, 4.4, 4.4);
            p.arc((cx - 3.6, cy - 3.6), 1.4, 0.0, std::f32::consts::TAU);
            p.arc((cx + 3.6, cy - 3.6), 1.4, 0.0, std::f32::consts::TAU);
            p.arc((cx - 3.6, cy + 3.6), 1.4, 0.0, std::f32::consts::TAU);
            p.arc((cx + 3.6, cy + 3.6), 1.4, 0.0, std::f32::consts::TAU);
        }
        Icon::Sun => {
            p.arc((cx, cy), 2.8, 0.0, std::f32::consts::TAU);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (s, c) = a.sin_cos();
                p.move_to(cx + c * 4.5, cy + s * 4.5)
                    .line_to(cx + c * 6.0, cy + s * 6.0);
            }
        }
        Icon::Moon => {
            p.move_to(cx + 2.0, cy - 5.0)
                .line_to(cx - 2.5, cy - 3.0)
                .line_to(cx - 4.0, cy + 1.0)
                .line_to(cx - 1.5, cy + 4.5)
                .line_to(cx + 3.5, cy + 4.0)
                .line_to(cx + 0.8, cy + 1.2)
                .line_to(cx + 0.8, cy - 2.2)
                .close();
        }
    }
    frame.stroke_path(&p, style, color, rect);
}

fn add_rect_path(p: &mut Path, x: f32, y: f32, w: f32, h: f32) {
    p.move_to(x, y)
        .line_to(x + w, y)
        .line_to(x + w, y + h)
        .line_to(x, y + h)
        .close();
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

pub fn grid_dimensions(card: Rect, cell_w: f32, line_h: f32) -> (usize, usize) {
    let inner_w = (card.w - TERM_PAD_X * 2.0).max(cell_w * 10.0);
    let inner_h = (card.h - PANE_HEADER_H - TERM_PAD_Y * 2.0).max(line_h * 4.0);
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
