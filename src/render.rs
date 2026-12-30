//! Rex-inspired pure-CPU UI & terminal grid renderer on `cpui-render 0.4.3`.
//!
//! Visual references:
//! - Rex official 2× Dark/Light screenshots (`ScreenshotMacDark@2x.webp`, `ScreenshotMac@2x.webp`)
//! - Rex local `merino-dark` / `merino-light` tokens (`themes.json`)
//! - User's Rex layout defaults (`sidebarWidth = 186`, vertical tabs, rounded pane cards,
//!   `inactivePaneFadeMode = both`, `bar` cursor, `14pt`).

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::Flags as CellFlags;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor};
use cpui_render::{CellSpan, Color, Font, FontWeight, Frame, LineCap, LineJoin, Path, Rect, StrokeStyle};

use crate::config::{Config, UpdateMode};
use crate::panes::{Axis, DividerHit, PaneId};
use crate::pty::PtyPane;
use crate::theme::{Theme, rgb, rgba};
use crate::updater::{CURRENT_VERSION, UpdateState};
use crate::workspace::Workspace;

pub const OUTER_GAP: f32 = 6.0;
pub const CARD_RADIUS: f32 = 8.0;
pub const PANE_HEADER_H: f32 = 32.0;
pub const TOP_BAR_H: f32 = 36.0;
pub const TERM_PAD_X: f32 = 12.0;
pub const TERM_PAD_Y: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitAction {
    ToggleSidebar,
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    ToggleTheme,
    ToggleSettings,
    PaneBody(PaneId),
    PaneSplitRight(PaneId),
    PaneSplitDown(PaneId),
    PaneZoom(PaneId),
    PaneClose(PaneId),
    SettingsClose,
    SettingsNoop,
    SettingsTheme(crate::theme::ThemeMode),
    SettingsFontSmaller,
    SettingsFontLarger,
    SettingsToggleBlink,
    SettingsUpdateMode(UpdateMode),
    SettingsUpdateAction,
}

#[derive(Debug, Default)]
pub struct HitMap {
    pub items: Vec<(Rect, HitAction)>,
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

    // Window canvas background (`--super-bg`).
    frame.rect(bounds, t.bg);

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

    let ws_x = sidebar_w + OUTER_GAP;
    let ws_y = if state.config.sidebar_visible {
        OUTER_GAP
    } else {
        TOP_BAR_H + OUTER_GAP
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

    hits
}

fn draw_sidebar(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    frame.rect(rect, t.sidebar);
    // Crisp 1px right divider separating sidebar from workspace canvas.
    frame.rect(Rect::new(rect.x + rect.w - 1.0, rect.y, 1.0, rect.h), t.border);

    // Top bar (38px): sidebar collapse toggle + new tab `+`.
    let top_h = 38.0;
    let toggle_btn = Rect::new(rect.x + 10.0, rect.y + 7.0, 26.0, 24.0);
    let new_btn = Rect::new(rect.x + rect.w - 36.0, rect.y + 7.0, 26.0, 24.0);
    draw_icon_button(frame, state, toggle_btn, Icon::Sidebar, false, hits, HitAction::ToggleSidebar);
    draw_icon_button(frame, state, new_btn, Icon::Plus, false, hits, HitAction::NewTab);

    // Subtle app wordmark in sidebar header.
    let ui_12_semi = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let title_y = rect.y + 23.0;
    frame.text(ui_12_semi, (rect.x + 42.0, title_y), "Forge", t.text_secondary, rect);

    // Vertical tab list (matching Rex left sidebar pill rows).
    let mut y = rect.y + top_h + 6.0;
    let footer_h = 42.0;
    let list_clip = Rect::new(rect.x, rect.y + top_h, rect.w - 1.0, (rect.h - top_h - footer_h).max(0.0));
    let ui_12_5 = Font::ui(12.5);
    let ui_11 = Font::ui(11.0);

    frame.within(list_clip, |frame| {
        for (idx, tab) in state.workspace.tabs.iter().enumerate() {
            let row = Rect::new(rect.x + 8.0, y, rect.w - 17.0, 40.0);
            let active = idx == state.workspace.active_tab;
            let hovered = is_hovered(state.hover_pos, row);

            if active {
                frame.rounded(row, 8.0, t.raised);
                frame.stroke_rounded(row, 8.0, StrokeStyle::new(1.0), t.border, list_clip);
            } else if hovered {
                frame.rounded(row, 8.0, t.hover);
            }

            // Small terminal badge icon on left (matching Rex sidebar app icons).
            let badge = Rect::new(row.x + 8.0, row.y + 10.0, 20.0, 20.0);
            frame.rounded(badge, 5.0, if active { t.accent_dim } else { t.selected });
            draw_icon(
                frame,
                Icon::Terminal,
                badge,
                if active { t.accent } else { t.text_secondary },
            );

            let (title, cwd) = state.workspace.tab_header(tab);
            let text_right = if hovered && state.workspace.tabs.len() > 1 {
                row.x + row.w - 26.0
            } else if tab.pane_count() > 1 {
                row.x + row.w - 24.0
            } else {
                row.x + row.w - 8.0
            };
            let text_clip = Rect::new(row.x + 34.0, row.y, (text_right - (row.x + 34.0)).max(10.0), row.h);

            let title_font = if active {
                ui_12_5.weight(FontWeight::MEDIUM)
            } else {
                ui_12_5
            };
            frame.text(
                title_font,
                (row.x + 34.0, row.y + 17.0),
                &title,
                if active { t.text } else { t.text_secondary },
                text_clip,
            );
            frame.text(
                ui_11,
                (row.x + 34.0, row.y + 32.0),
                &cwd,
                t.text_tertiary,
                text_clip,
            );

            hits.items.push((row, HitAction::SelectTab(idx)));

            if hovered && state.workspace.tabs.len() > 1 {
                let close_r = Rect::new(row.x + row.w - 24.0, row.y + 10.0, 20.0, 20.0);
                draw_icon_button(frame, state, close_r, Icon::Close, false, hits, HitAction::CloseTab(idx));
            } else if tab.pane_count() > 1 {
                let count_str = tab.pane_count().to_string();
                let pill = Rect::new(row.x + row.w - 22.0, row.y + 12.0, 16.0, 16.0);
                frame.rounded(pill, 4.0, t.selected);
                let w = frame.measure(ui_11, &count_str);
                frame.text(
                    ui_11,
                    (pill.x + (pill.w - w) * 0.5, pill.y + 12.0),
                    &count_str,
                    t.text_secondary,
                    pill,
                );
            }

            y += 44.0;
        }
    });

    // Bottom utility bar (matching Rex bottom-left settings & theme icons).
    let foot_y = rect.y + rect.h - footer_h;
    frame.rect(Rect::new(rect.x + 10.0, foot_y, rect.w - 21.0, 1.0), t.border);

    let settings_btn = Rect::new(rect.x + 10.0, foot_y + 9.0, 26.0, 24.0);
    let theme_btn = Rect::new(rect.x + rect.w - 37.0, foot_y + 9.0, 26.0, 24.0);
    draw_icon_button(
        frame,
        state,
        settings_btn,
        Icon::Settings,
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

    // Subtle update dot/badge when an update is available or ready to restart.
    let update_badge = match state.update_state {
        UpdateState::Available(_) => Some(("有更新", t.accent)),
        UpdateState::ReadyToRestart(_) => Some(("重启更新", t.success)),
        UpdateState::Downloading(_) => Some(("下载中", t.accent)),
        _ => None,
    };
    if let Some((label, color)) = update_badge {
        let badge_r = Rect::new(rect.x + 42.0, foot_y + 10.0, rect.w - 84.0, 22.0);
        frame.rounded(badge_r, 6.0, t.accent_dim);
        let f = Font::ui(11.0).weight(FontWeight::MEDIUM);
        let w = frame.measure(f, label);
        frame.text(f, (badge_r.x + (badge_r.w - w) * 0.5, badge_r.y + 15.0), label, color, badge_r);
        hits.items.push((badge_r, HitAction::ToggleSettings));
    }
}

fn draw_collapsed_topbar(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    frame.rect(rect, t.bg);
    frame.rect(Rect::new(rect.x, rect.y + rect.h - 1.0, rect.w, 1.0), t.border);

    let toggle_btn = Rect::new(8.0, 6.0, 26.0, 24.0);
    draw_icon_button(frame, state, toggle_btn, Icon::Sidebar, false, hits, HitAction::ToggleSidebar);

    // Compact horizontal capsule tabs (matching Rex `k2w5nc-dark.webp`).
    let mut x = 42.0;
    let right_reserved = 104.0;
    let ui_12 = Font::ui(12.0);
    for (idx, tab) in state.workspace.tabs.iter().enumerate() {
        if x + 90.0 > rect.w - right_reserved {
            break;
        }
        let (title, cwd) = state.workspace.tab_header(tab);
        let label = format!("{title}  {cwd}");
        let pill_w = (frame.measure(ui_12, &label) + 28.0).clamp(96.0, 210.0);
        let pill = Rect::new(x, 5.0, pill_w, 26.0);
        let active = idx == state.workspace.active_tab;
        if active {
            frame.rounded(pill, 7.0, t.raised);
            frame.stroke_rounded(pill, 7.0, StrokeStyle::new(1.0), t.border, rect);
        } else if is_hovered(state.hover_pos, pill) {
            frame.rounded(pill, 7.0, t.hover);
        }
        let clip = Rect::new(pill.x + 10.0, pill.y, pill.w - 20.0, pill.h);
        frame.text(
            ui_12,
            (pill.x + 10.0, pill.y + 17.0),
            &label,
            if active { t.text } else { t.text_secondary },
            clip,
        );
        hits.items.push((pill, HitAction::SelectTab(idx)));
        x += pill_w + 6.0;
    }

    let new_btn = Rect::new(rect.w - 94.0, 6.0, 26.0, 24.0);
    let theme_btn = Rect::new(rect.w - 64.0, 6.0, 26.0, 24.0);
    let settings_btn = Rect::new(rect.w - 34.0, 6.0, 26.0, 24.0);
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
        Icon::Settings,
        state.settings_open,
        hits,
        HitAction::ToggleSettings,
    );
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
    cell_w: f32,
    line_h: f32,
    baseline_off: f32,
    hits: &mut HitMap,
) -> (Rect, Option<Rect>) {
    let t = state.theme;
    let card_bg = if dim_inactive { t.pane_inactive } else { t.term_bg };
    let border_col = if is_active { t.border_strong } else { t.border };

    // Rounded Rex terminal card + 1px hairline border.
    frame.rounded(card, CARD_RADIUS, card_bg);
    frame.stroke_rounded(card, CARD_RADIUS, StrokeStyle::new(1.0), border_col, card);

    // Pane header bar (`32px`, matching Rex).
    let header = Rect::new(card.x + 1.0, card.y + 1.0, (card.w - 2.0).max(0.0), PANE_HEADER_H);
    frame.rect(
        Rect::new(card.x + 1.0, card.y + PANE_HEADER_H, (card.w - 2.0).max(0.0), 1.0),
        t.border,
    );

    // Pane header left: small icon + title + muted cwd (`zsh ~/Projects/forge`).
    let icon_r = Rect::new(header.x + 10.0, header.y + 8.0, 16.0, 16.0);
    let title_col = if dim_inactive { t.text_secondary } else { t.text };
    let cwd_col = if dim_inactive { t.text_tertiary } else { t.text_secondary };
    draw_icon(frame, Icon::Terminal, icon_r, title_col);

    let show_controls = is_active || is_hovered(state.hover_pos, card);
    let controls_w = if show_controls { 116.0 } else { 12.0 };
    let text_clip = Rect::new(
        header.x + 30.0,
        header.y,
        (header.w - 30.0 - controls_w).max(20.0),
        header.h,
    );
    let title_font = Font::ui(12.5).weight(FontWeight::MEDIUM);
    let cwd_font = Font::ui(12.0);
    let title = pane.display_title();
    let cwd = pane.display_cwd();
    let title_w = frame.measure(title_font, title);
    let baseline = header.y + 20.0;
    frame.text(title_font, (header.x + 30.0, baseline), title, title_col, text_clip);
    frame.text(
        cwd_font,
        (header.x + 30.0 + title_w + 8.0, baseline),
        &cwd,
        cwd_col,
        text_clip,
    );

    // Register card body click BEFORE header buttons so buttons take priority.
    hits.items.push((card, HitAction::PaneBody(pane.id)));

    if show_controls && card.w > 180.0 {
        let mut bx = header.x + header.w - 30.0;
        let by = header.y + 4.0;
        draw_icon_button(
            frame,
            state,
            Rect::new(bx, by, 24.0, 24.0),
            Icon::Close,
            false,
            hits,
            HitAction::PaneClose(pane.id),
        );
        bx -= 26.0;
        draw_icon_button(
            frame,
            state,
            Rect::new(bx, by, 24.0, 24.0),
            Icon::Zoom,
            is_zoomed,
            hits,
            HitAction::PaneZoom(pane.id),
        );
        bx -= 26.0;
        draw_icon_button(
            frame,
            state,
            Rect::new(bx, by, 24.0, 24.0),
            Icon::SplitDown,
            false,
            hits,
            HitAction::PaneSplitDown(pane.id),
        );
        bx -= 26.0;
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

    // Terminal grid inner area.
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
    let dim_factor = if dim_inactive { 0.34 } else { 0.0 };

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

        // Cursor rendering (`bar` default matching Rex).
        let cursor_row = cursor.point.line.0 + display_offset;
        let cursor_col = cursor.point.column.0;
        let cursor_rect = if cursor_row >= 0 && (cursor_row as usize) < screen_lines {
            let cx = grid.x + cursor_col as f32 * cell_w;
            let cy = grid.y + cursor_row as f32 * line_h;
            let r = Rect::new(cx, cy, cell_w, line_h);
            if is_active && state.cursor_visible && cursor.shape != CursorShape::Hidden {
                let col = if state.window_focused {
                    t.tt_cursor
                } else {
                    t.text_tertiary
                };
                match cursor.shape {
                    CursorShape::Beam => {
                        frame.rounded(Rect::new(cx, cy + 1.0, 2.0, (line_h - 2.0).max(4.0)), 1.0, col);
                    }
                    CursorShape::Underline => {
                        frame.rect(Rect::new(cx, cy + line_h - 2.0, cell_w, 2.0), col);
                    }
                    CursorShape::HollowBlock => {
                        frame.stroke_rounded(Rect::new(cx, cy + 1.0, cell_w, line_h - 2.0), 2.0, StrokeStyle::new(1.0), col, grid);
                    }
                    CursorShape::Block => {
                        frame.rounded(Rect::new(cx, cy + 1.0, cell_w, line_h - 2.0), 2.0, col.alpha(0.72));
                    }
                    CursorShape::Hidden => {}
                }
            }

            // Inline IME preedit overlay (Chinese Fcitx composition right at cursor!).
            if is_active && !state.preedit.is_empty() {
                let pre_w = (frame.measure(base_font, state.preedit) + 10.0).max(cell_w * 2.0);
                let pre_x = cx.min((grid.x + grid.w - pre_w).max(grid.x));
                let pre_rect = Rect::new(pre_x - 4.0, cy, pre_w, line_h);
                frame.rounded(pre_rect, 4.0, t.raised);
                frame.stroke_rounded(pre_rect, 4.0, StrokeStyle::new(1.0), t.accent, grid);
                frame.text(base_font, (pre_x + 1.0, cy + baseline_off), state.preedit, t.text, pre_rect);
                let caret_prefix = &state.preedit[..state.preedit_caret.min(state.preedit.len())];
                let caret_x = pre_x + 1.0 + frame.measure(base_font, caret_prefix);
                frame.rect(Rect::new(caret_x, cy + 2.0, 1.5, (line_h - 4.0).max(4.0)), t.accent);
            }

            Some(r)
        } else {
            None
        };

        // Scrollback pill indicator when viewing history.
        if display_offset > 0 {
            let msg = format!("↑ {display_offset}");
            let f = Font::ui(11.0).weight(FontWeight::MEDIUM);
            let w = frame.measure(f, &msg) + 14.0;
            let pill = Rect::new(grid.x + grid.w - w - 4.0, grid.y + 4.0, w, 20.0);
            frame.rounded(pill, 6.0, t.raised);
            frame.stroke_rounded(pill, 6.0, StrokeStyle::new(1.0), t.border, grid);
            frame.text(f, (pill.x + 7.0, pill.y + 14.0), &msg, t.text_secondary, pill);
        }

        cursor_rect
    })
}

fn draw_settings_modal(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    bounds: Rect,
    hits: &mut HitMap,
) {
    let t = state.theme;
    // Backdrop dims workspace and absorbs clicks outside modal.
    frame.rect(bounds, rgba(0, 0, 0, if t.is_dark { 130 } else { 75 }));
    hits.items.push((bounds, HitAction::SettingsClose));

    let mw = 440.0_f32.min(bounds.w - 32.0);
    let mh = 344.0_f32.min(bounds.h - 32.0);
    let modal = Rect::new(
        ((bounds.w - mw) * 0.5).round(),
        ((bounds.h - mh) * 0.5).round(),
        mw,
        mh,
    );
    frame.rounded(modal, 12.0, t.raised);
    frame.stroke_rounded(modal, 12.0, StrokeStyle::new(1.0), t.border_strong, bounds);
    hits.items.push((modal, HitAction::SettingsNoop));

    let title_f = Font::ui(14.0).weight(FontWeight::SEMIBOLD);
    let label_f = Font::ui(12.5);
    let muted_f = Font::ui(11.5);

    frame.text(title_f, (modal.x + 20.0, modal.y + 30.0), "设置", t.text, modal);
    let close_r = Rect::new(modal.x + modal.w - 40.0, modal.y + 13.0, 26.0, 26.0);
    draw_icon_button(frame, state, close_r, Icon::Close, false, hits, HitAction::SettingsClose);
    frame.rect(Rect::new(modal.x + 1.0, modal.y + 48.0, modal.w - 2.0, 1.0), t.border);

    let mut y = modal.y + 64.0;
    let row_h = 40.0;
    let left_x = modal.x + 20.0;
    let right_x = modal.x + modal.w - 20.0;

    // 1. Theme
    frame.text(label_f, (left_x, y + 22.5), "外观主题", t.text, modal);
    let dark_btn = Rect::new(right_x - 168.0, y + 5.0, 80.0, 26.0);
    let light_btn = Rect::new(right_x - 82.0, y + 5.0, 82.0, 26.0);
    draw_pill_button(
        frame,
        state,
        dark_btn,
        "深色",
        state.config.theme == crate::theme::ThemeMode::Dark,
        hits,
        HitAction::SettingsTheme(crate::theme::ThemeMode::Dark),
    );
    draw_pill_button(
        frame,
        state,
        light_btn,
        "浅色",
        state.config.theme == crate::theme::ThemeMode::Light,
        hits,
        HitAction::SettingsTheme(crate::theme::ThemeMode::Light),
    );
    y += row_h;

    // 2. Font size
    frame.text(label_f, (left_x, y + 22.5), "终端字号", t.text, modal);
    let minus_r = Rect::new(right_x - 114.0, y + 5.0, 28.0, 26.0);
    let plus_r = Rect::new(right_x - 28.0, y + 5.0, 28.0, 26.0);
    draw_pill_button(frame, state, minus_r, "−", false, hits, HitAction::SettingsFontSmaller);
    let size_txt = format!("{} pt", state.config.font_size.round() as i32);
    let sw = frame.measure(label_f, &size_txt);
    let mid_x = (minus_r.x + minus_r.w + plus_r.x) * 0.5;
    frame.text(label_f, (mid_x - sw * 0.5, y + 22.5), &size_txt, t.text, modal);
    draw_pill_button(frame, state, plus_r, "+", false, hits, HitAction::SettingsFontLarger);
    y += row_h;

    // 3. Cursor blink
    frame.text(label_f, (left_x, y + 22.5), "光标闪烁", t.text, modal);
    let blink_btn = Rect::new(right_x - 82.0, y + 5.0, 82.0, 26.0);
    draw_pill_button(
        frame,
        state,
        blink_btn,
        if state.config.cursor_blink { "开启" } else { "关闭" },
        state.config.cursor_blink,
        hits,
        HitAction::SettingsToggleBlink,
    );
    y += row_h;

    // 4. Update mode
    frame.text(label_f, (left_x, y + 22.5), "更新方式", t.text, modal);
    let prompt_btn = Rect::new(right_x - 168.0, y + 5.0, 80.0, 26.0);
    let auto_btn = Rect::new(right_x - 82.0, y + 5.0, 82.0, 26.0);
    draw_pill_button(
        frame,
        state,
        prompt_btn,
        "手动确认",
        state.config.update_mode == UpdateMode::Prompt || !state.supports_silent_auto,
        hits,
        HitAction::SettingsUpdateMode(UpdateMode::Prompt),
    );
    draw_pill_button(
        frame,
        state,
        auto_btn,
        if state.supports_silent_auto { "自动静默" } else { "RPM 手动" },
        state.config.update_mode == UpdateMode::Auto && state.supports_silent_auto,
        hits,
        HitAction::SettingsUpdateMode(UpdateMode::Auto),
    );
    y += row_h;

    // 5. Version & Update action
    let ver_line = format!("版本 v{CURRENT_VERSION}");
    frame.text(label_f, (left_x, y + 22.5), &ver_line, t.text, modal);
    let (btn_label, btn_active) = match state.update_state {
        UpdateState::Idle => ("检查更新".to_string(), false),
        UpdateState::Checking => ("检查中…".to_string(), false),
        UpdateState::UpToDate => ("已是最新".to_string(), false),
        UpdateState::Available(info) => (format!("更新 v{}", info.version), true),
        UpdateState::Downloading(v) => (format!("下载 v{v}…"), false),
        UpdateState::ReadyToRestart(v) => (format!("重启 v{v}"), true),
        UpdateState::Error(_) => ("重试检查".to_string(), false),
    };
    let upd_w = (frame.measure(label_f, &btn_label) + 22.0).clamp(84.0, 150.0);
    let upd_btn = Rect::new(right_x - upd_w, y + 5.0, upd_w, 26.0);
    draw_pill_button(frame, state, upd_btn, &btn_label, btn_active, hits, HitAction::SettingsUpdateAction);
    y += row_h;

    if let UpdateState::Error(err) = state.update_state {
        frame.text(muted_f, (left_x, y + 10.0), err, t.danger, modal);
    } else {
        let font_note = if state.config.font_family.is_empty() {
            "默认字体: JetBrains Mono + Nerd Symbols (中文走系统回退)"
        } else {
            "字体覆盖已启用 (~/.config/forge/config.toml)"
        };
        frame.text(muted_f, (left_x, y + 14.0), font_note, t.text_tertiary, modal);
    }

    // Bottom shortcut hint line.
    frame.rect(Rect::new(modal.x + 1.0, modal.y + modal.h - 40.0, modal.w - 2.0, 1.0), t.border);
    let shortcuts = "Ctrl+Shift+T 新标签  ·  D/E 分屏  ·  W 关闭  ·  B 侧栏  ·  C/V 复制粘贴";
    frame.text(muted_f, (left_x, modal.y + modal.h - 16.0), shortcuts, t.text_secondary, modal);
}

fn draw_pill_button(
    frame: &mut Frame<'_>,
    state: &RenderState<'_>,
    rect: Rect,
    label: &str,
    active: bool,
    hits: &mut HitMap,
    action: HitAction,
) {
    let t = state.theme;
    let hovered = is_hovered(state.hover_pos, rect);
    let bg = if active {
        t.accent_solid
    } else if hovered {
        t.selected
    } else {
        t.sidebar
    };
    let fg = if active { t.accent_on_solid } else { t.text };
    frame.rounded(rect, 6.0, bg);
    if !active {
        frame.stroke_rounded(rect, 6.0, StrokeStyle::new(1.0), t.border, rect);
    }
    let f = Font::ui(12.0).weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL });
    let w = frame.measure(f, label);
    frame.text(f, (rect.x + (rect.w - w) * 0.5, rect.y + 17.5), label, fg, rect);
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
    Settings,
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
    let color = if active || hovered { t.text } else { t.text_secondary };
    draw_icon(frame, icon, rect, color);
    hits.items.push((rect, action));
}

fn draw_icon(frame: &mut Frame<'_>, icon: Icon, rect: Rect, color: Color) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let style = StrokeStyle::new(1.35)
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
        Icon::Terminal => {
            p.move_to(cx - 4.2, cy - 2.8)
                .line_to(cx - 1.2, cy)
                .line_to(cx - 4.2, cy + 2.8);
            p.move_to(cx + 0.5, cy + 2.8).line_to(cx + 4.2, cy + 2.8);
        }
        Icon::SplitRight => {
            add_rect_path(&mut p, cx - 6.0, cy - 5.0, 12.0, 10.0);
            p.move_to(cx, cy - 5.0).line_to(cx, cy + 5.0);
        }
        Icon::SplitDown => {
            add_rect_path(&mut p, cx - 6.0, cy - 5.0, 12.0, 10.0);
            p.move_to(cx - 6.0, cy).line_to(cx + 6.0, cy);
        }
        Icon::Zoom => {
            p.move_to(cx - 4.5, cy - 1.5)
                .line_to(cx - 4.5, cy - 4.5)
                .line_to(cx - 1.5, cy - 4.5);
            p.move_to(cx + 4.5, cy + 1.5)
                .line_to(cx + 4.5, cy + 4.5)
                .line_to(cx + 1.5, cy + 4.5);
            p.move_to(cx - 4.2, cy - 4.2).line_to(cx - 0.8, cy - 0.8);
            p.move_to(cx + 4.2, cy + 4.2).line_to(cx + 0.8, cy + 0.8);
        }
        Icon::Close => {
            p.move_to(cx - 3.8, cy - 3.8).line_to(cx + 3.8, cy + 3.8);
            p.move_to(cx + 3.8, cy - 3.8).line_to(cx - 3.8, cy + 3.8);
        }
        Icon::Settings => {
            // Clean 3-line slider/menu icon matching Rex bottom-left icon.
            p.move_to(cx - 5.5, cy - 3.5).line_to(cx + 5.5, cy - 3.5);
            p.move_to(cx - 5.5, cy).line_to(cx + 5.5, cy);
            p.move_to(cx - 5.5, cy + 3.5).line_to(cx + 5.5, cy + 3.5);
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

fn is_hovered(hover: Option<(f32, f32)>, rect: Rect) -> bool {
    hover.is_some_and(|(x, y)| rect_contains(rect, x, y))
}

fn resolve_ansi_color(color: AnsiColor, t: &Theme, is_fg: bool, bold: bool) -> Color {
    match color {
        AnsiColor::Spec(rgb_val) => rgb(rgb_val.r, rgb_val.g, rgb_val.b),
        AnsiColor::Indexed(idx) => {
            let idx = if is_fg && bold && idx < 8 { idx + 8 } else { idx };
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

/// Computes `(cols, rows)` fitting inside a pane card's inner grid area.
pub fn grid_dimensions(card: Rect, cell_w: f32, line_h: f32) -> (usize, usize) {
    let inner_w = (card.w - TERM_PAD_X * 2.0).max(cell_w * 10.0);
    let inner_h = (card.h - PANE_HEADER_H - TERM_PAD_Y * 2.0).max(line_h * 4.0);
    let cols = (inner_w / cell_w).floor().max(10.0) as usize;
    let rows = (inner_h / line_h).floor().max(4.0) as usize;
    (cols, rows)
}

/// Computes split share from pointer `(x, y)` inside `divider.container`.
pub fn share_from_pointer(divider: DividerHit, x: f32, y: f32) -> f32 {
    match divider.axis {
        Axis::Horizontal => ((x - divider.container.x) / divider.container.w.max(1.0)).clamp(0.15, 0.85),
        Axis::Vertical => ((y - divider.container.y) / divider.container.h.max(1.0)).clamp(0.15, 0.85),
    }
}
