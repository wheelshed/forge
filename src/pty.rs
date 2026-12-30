//! PTY + `alacritty_terminal 0.26` session wrapper.
//!
//! Reference: ELYTerminal (`src/term/pty.rs`) and Alacritty (`alacritty_terminal`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, Notify, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty::{self, Options as PtyOptions, Shell};
use alacritty_terminal::vte::ansi::{
    ClearMode, CursorShape, CursorStyle, Handler as AnsiHandler, Processor, Rgb,
};
use winit::event_loop::EventLoopProxy;

use crate::config::Config;
use crate::panes::PaneId;

pub enum UserEvent {
    PtyWake(PaneId),
    PtyTitle(PaneId, String),
    PtyExit(PaneId),
    PtyWrite(PaneId, String),
    PtyColorRequest(PaneId, usize, Arc<dyn Fn(Rgb) -> String + Sync + Send + 'static>),
    PtySizeRequest(
        PaneId,
        Arc<dyn Fn(WindowSize) -> String + Sync + Send + 'static>,
    ),
    PtyClipboardStore(String),
    UpdaterTick,
    FontsLoaded(Vec<String>),
    #[cfg(all(unix, not(target_os = "macos")))]
    SystemTheme(bool),
    #[cfg(all(unix, not(target_os = "macos")))]
    XimWake,
}

impl std::fmt::Debug for UserEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PtyWake(id) => f.debug_tuple("PtyWake").field(id).finish(),
            Self::PtyTitle(id, t) => f.debug_tuple("PtyTitle").field(id).field(t).finish(),
            Self::PtyExit(id) => f.debug_tuple("PtyExit").field(id).finish(),
            Self::PtyWrite(id, _) => f.debug_tuple("PtyWrite").field(id).finish(),
            Self::PtyColorRequest(id, idx, _) => {
                f.debug_tuple("PtyColorRequest").field(id).field(idx).finish()
            }
            Self::PtySizeRequest(id, _) => f.debug_tuple("PtySizeRequest").field(id).finish(),
            Self::PtyClipboardStore(_) => write!(f, "PtyClipboardStore"),
            Self::UpdaterTick => write!(f, "UpdaterTick"),
            Self::FontsLoaded(v) => f.debug_tuple("FontsLoaded").field(&v.len()).finish(),
            #[cfg(all(unix, not(target_os = "macos")))]
            Self::SystemTheme(d) => f.debug_tuple("SystemTheme").field(d).finish(),
            #[cfg(all(unix, not(target_os = "macos")))]
            Self::XimWake => write!(f, "XimWake"),
        }
    }
}

#[derive(Clone)]
pub struct PaneListener {
    pane_id: PaneId,
    proxy: Option<EventLoopProxy<UserEvent>>,
}

impl EventListener for PaneListener {
    fn send_event(&self, event: Event) {
        let Some(proxy) = &self.proxy else {
            return;
        };
        match event {
            Event::Wakeup => {
                let _ = proxy.send_event(UserEvent::PtyWake(self.pane_id));
            }
            Event::Title(title) => {
                let _ = proxy.send_event(UserEvent::PtyTitle(self.pane_id, title));
            }
            Event::ResetTitle => {
                let _ = proxy.send_event(UserEvent::PtyTitle(self.pane_id, String::new()));
            }
            Event::ChildExit(_) | Event::Exit => {
                let _ = proxy.send_event(UserEvent::PtyExit(self.pane_id));
            }
            Event::PtyWrite(text) => {
                let _ = proxy.send_event(UserEvent::PtyWrite(self.pane_id, text));
            }
            Event::ColorRequest(index, formatter) => {
                let _ = proxy.send_event(UserEvent::PtyColorRequest(
                    self.pane_id,
                    index,
                    formatter,
                ));
            }
            Event::TextAreaSizeRequest(formatter) => {
                let _ = proxy.send_event(UserEvent::PtySizeRequest(self.pane_id, formatter));
            }
            Event::ClipboardStore(_, text) => {
                let _ = proxy.send_event(UserEvent::PtyClipboardStore(text));
            }
            _ => {}
        }
    }
}

pub struct PtyPane {
    pub id: PaneId,
    pub term: Arc<FairMutex<Term<PaneListener>>>,
    notifier: Option<Notifier>,
    child_pid: Option<u32>,
    pub title: String,
    pub default_title: String,
    pub cwd: PathBuf,
    pub cols: usize,
    pub rows: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SpawnGrid {
    pub cols: usize,
    pub rows: usize,
    pub cell_w: u16,
    pub cell_h: u16,
}

impl PtyPane {
    pub fn spawn(
        id: PaneId,
        config: &Config,
        cwd: PathBuf,
        grid: SpawnGrid,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<Self, String> {
        let cols = grid.cols.max(10);
        let rows = grid.rows.max(4);
        let listener = PaneListener {
            pane_id: id,
            proxy: Some(proxy),
        };
        let term_cfg = build_term_config(config);
        let size = TermSize::new(cols, rows);
        let term = Arc::new(FairMutex::new(Term::new(term_cfg, &size, listener.clone())));

        let shell_program = resolve_shell(&config.shell);
        let default_title = PathBuf::from(&shell_program)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("shell")
            .to_string();

        let mut env = HashMap::new();
        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
        env.insert("TERM_PROGRAM".into(), "forge".into());
        env.insert("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into());
        if std::env::var_os("LANG").is_none() {
            env.insert("LANG".into(), "en_US.UTF-8".into());
        }

        let pty_opts = PtyOptions {
            shell: Some(Shell::new(shell_program, Vec::new())),
            working_directory: Some(cwd.clone()),
            drain_on_exit: true,
            env,
            #[cfg(target_os = "windows")]
            escape_args: false,
        };
        let window_size = WindowSize {
            num_lines: rows as u16,
            num_cols: cols as u16,
            cell_width: grid.cell_w.max(1),
            cell_height: grid.cell_h.max(1),
        };
        let pty = tty::new(&pty_opts, window_size, id).map_err(|e| format!("PTY 启动失败: {e}"))?;
        let child_pid = pty_child_pid(&pty);

        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)
            .map_err(|e| format!("PTY 事件循环失败: {e}"))?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self {
            id,
            term,
            notifier: Some(notifier),
            child_pid,
            title: String::new(),
            default_title,
            cwd,
            cols,
            rows,
        })
    }

    /// Creates a live `alacritty_terminal::Term` fed directly with VT/ANSI bytes (for offscreen
    /// screenshot verification and tests without spawning a shell).
    pub fn from_ansi_demo(
        id: PaneId,
        title: impl Into<String>,
        cwd: impl Into<PathBuf>,
        cols: usize,
        rows: usize,
        ansi_bytes: &[u8],
    ) -> Self {
        let listener = PaneListener {
            pane_id: id,
            proxy: None,
        };
        let term_cfg = build_term_config(&Config::default());
        let size = TermSize::new(cols, rows);
        let mut term = Term::new(term_cfg, &size, listener);
        let mut processor: Processor = Processor::new();
        processor.advance(&mut term, ansi_bytes);
        let title = title.into();
        Self {
            id,
            term: Arc::new(FairMutex::new(term)),
            notifier: None,
            child_pid: None,
            title: title.clone(),
            default_title: title,
            cwd: cwd.into(),
            cols,
            rows,
        }
    }

    pub fn display_title(&self) -> &str {
        if self.title.is_empty() {
            &self.default_title
        } else {
            &self.title
        }
    }

    pub fn display_cwd(&self) -> String {
        if let Some(home) = dirs::home_dir()
            && let Ok(rel) = self.cwd.strip_prefix(&home)
        {
            if rel.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~/{}", rel.display());
        }
        self.cwd.display().to_string()
    }

    pub fn write_bytes(&self, bytes: Vec<u8>) {
        if let Some(notifier) = &self.notifier
            && !bytes.is_empty()
        {
            notifier.notify(bytes);
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize, cell_w: u16, cell_h: u16) {
        let cols = cols.max(10);
        let rows = rows.max(4);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let size = TermSize::new(cols, rows);
        self.term.lock().resize(size);
        if let Some(notifier) = &self.notifier {
            let _ = notifier.0.send(Msg::Resize(WindowSize {
                num_lines: rows as u16,
                num_cols: cols as u16,
                cell_width: cell_w.max(1),
                cell_height: cell_h.max(1),
            }));
        }
    }

    pub fn scroll_lines(&self, delta: i32) {
        if delta == 0 {
            return;
        }
        self.term.lock().scroll_display(Scroll::Delta(delta));
    }

    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    pub fn clear_screen(&self) {
        let mut term = self.term.lock();
        term.clear_screen(ClearMode::All);
        term.clear_screen(ClearMode::Saved);
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn start_selection(&self, col: usize, row: usize, side: Side, kind: SelectionType) {
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let max_col = term.columns().saturating_sub(1);
        let point = Point::new(Line(row as i32 - offset), Column(col.min(max_col)));
        term.selection = Some(Selection::new(kind, point, side));
    }

    pub fn update_selection(&self, col: usize, row: usize, side: Side) {
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let max_col = term.columns().saturating_sub(1);
        let point = Point::new(Line(row as i32 - offset), Column(col.min(max_col)));
        if let Some(sel) = term.selection.as_mut() {
            sel.update(point, side);
        }
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn selection_to_string(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    /// Refreshes `self.cwd` from `/proc/<pid>/cwd` on Linux so Rex pane headers stay live.
    pub fn refresh_cwd(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(pid) = self.child_pid
            && let Ok(path) = std::fs::read_link(format!("/proc/{pid}/cwd"))
        {
            self.cwd = path;
        }
        let _ = self.child_pid;
    }
}

impl Drop for PtyPane {
    fn drop(&mut self) {
        if let Some(notifier) = self.notifier.take() {
            let _ = notifier.0.send(Msg::Shutdown);
        }
    }
}

fn build_term_config(config: &Config) -> TermConfig {
    let shape = match config.cursor_style {
        crate::config::CursorStylePref::Bar => CursorShape::Beam,
        crate::config::CursorStylePref::Block => CursorShape::Block,
        crate::config::CursorStylePref::Underline => CursorShape::Underline,
    };
    TermConfig {
        scrolling_history: config.scrollback,
        default_cursor_style: CursorStyle {
            shape,
            blinking: config.cursor_blink,
        },
        ..TermConfig::default()
    }
}

fn resolve_shell(configured: &str) -> String {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if let Ok(shell) = std::env::var("SHELL")
        && !shell.trim().is_empty()
    {
        return shell;
    }
    "/bin/bash".to_string()
}

#[cfg(unix)]
fn pty_child_pid(pty: &tty::Pty) -> Option<u32> {
    Some(pty.child().id())
}

#[cfg(not(unix))]
fn pty_child_pid(_pty: &tty::Pty) -> Option<u32> {
    None
}
