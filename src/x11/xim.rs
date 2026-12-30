//! Linux X11 async XIM client using `zed-xim` + `x11rb`.
//!
//! Architecture reference: Winc (`crates/winc-app/src/x11/xim.rs`).
//! Directly negotiates XIM `PreeditCallbacks` and sends `XNSpotLocation` over X11 so
//! Fcitx/IBus Chinese input works reliably with inline preedit and cursor-following candidate
//! windows even on older `libX11` (`el8` / `glibc 2.28`).

use std::collections::VecDeque;
use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpui_render::Rect;
use winit::event::{ElementState, Ime, KeyEvent};
use winit::event_loop::EventLoopProxy;
use winit::keyboard::ModifiersState;
use winit::window::Window as WinitWindow;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt as _, EventMask, KeyPressEvent, Window,
};
use x11rb::rust_connection::RustConnection;
use zed_xim::x11rb::{HasConnection, X11rbClient};
use zed_xim::{
    AttributeName, CaretDirection, CaretStyle, Client, ClientError, ClientHandler, Feedback,
    ForwardEventFlag, InputStyle, Point, PreeditDrawStatus,
};

use crate::pty::UserEvent;

pub enum XimEvent {
    Ime(Ime),
    Key(KeyEvent, ModifiersState),
}

type XimClient = X11rbClient<RustConnection>;

const OPEN_TIMEOUT: Duration = Duration::from_millis(800);
const RAW_KEY_TIMEOUT: Duration = Duration::from_millis(40);
const PENDING_TTL: Duration = Duration::from_secs(4);
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

struct PendingKey {
    detail: u8,
    event: KeyEvent,
    mods: ModifiersState,
    sent_at: Instant,
}

struct Handler {
    window: Window,
    im_id: Option<u16>,
    ic_id: Option<u16>,
    preedit: String,
    caret: usize,
    composing: bool,
    pending: VecDeque<PendingKey>,
    events: VecDeque<XimEvent>,
    spot: (i16, i16),
}

impl Handler {
    fn new(window: Window) -> Self {
        Self {
            window,
            im_id: None,
            ic_id: None,
            preedit: String::new(),
            caret: 0,
            composing: false,
            pending: VecDeque::new(),
            events: VecDeque::new(),
            spot: (0, 0),
        }
    }

    fn clear_stale(&mut self) {
        let now = Instant::now();
        while self
            .pending
            .front()
            .is_some_and(|p| now.duration_since(p.sent_at) > PENDING_TTL)
        {
            self.pending.pop_front();
        }
    }
}

impl ClientHandler<XimClient> for Handler {
    fn handle_connect(&mut self, client: &mut XimClient) -> Result<(), ClientError> {
        let locale = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_CTYPE"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_else(|_| "en_US.UTF-8".to_string());
        client.open(&locale)
    }

    fn handle_open(
        &mut self,
        client: &mut XimClient,
        input_method_id: u16,
    ) -> Result<(), ClientError> {
        self.im_id = Some(input_method_id);
        let spot = Point {
            x: self.spot.0,
            y: self.spot.1,
        };
        let attrs = client
            .build_ic_attributes()
            .push(
                AttributeName::InputStyle,
                InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING,
            )
            .push(AttributeName::ClientWindow, self.window)
            .push(AttributeName::FocusWindow, self.window)
            .nested_list(AttributeName::PreeditAttributes, |b| {
                b.push(AttributeName::SpotLocation, spot);
            })
            .build();
        client.create_ic(input_method_id, attrs)
    }

    fn handle_create_ic(
        &mut self,
        client: &mut XimClient,
        input_method_id: u16,
        input_context_id: u16,
    ) -> Result<(), ClientError> {
        self.im_id = Some(input_method_id);
        self.ic_id = Some(input_context_id);
        client.set_focus(input_method_id, input_context_id)?;
        let _ = client.conn().flush();
        Ok(())
    }

    fn handle_commit(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
        text: &str,
    ) -> Result<(), ClientError> {
        if self.composing {
            self.composing = false;
            self.preedit.clear();
            self.caret = 0;
            self.events.push_back(XimEvent::Ime(Ime::Preedit(String::new(), None)));
        }
        if !text.is_empty() {
            self.events.push_back(XimEvent::Ime(Ime::Commit(text.to_string())));
        }
        Ok(())
    }

    fn handle_forward_event(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
        _flag: ForwardEventFlag,
        xev: KeyPressEvent,
    ) -> Result<(), ClientError> {
        if let Some(pos) = self.pending.iter().position(|p| p.detail == xev.detail)
            && let Some(key) = self.pending.remove(pos)
        {
            self.events.push_back(XimEvent::Key(key.event, key.mods));
        }
        Ok(())
    }

    fn handle_preedit_start(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
    ) -> Result<(), ClientError> {
        self.composing = true;
        self.preedit.clear();
        self.caret = 0;
        Ok(())
    }

    fn handle_preedit_draw(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
        caret: i32,
        chg_first: i32,
        chg_len: i32,
        status: PreeditDrawStatus,
        preedit_string: &str,
        _feedbacks: Vec<Feedback>,
    ) -> Result<(), ClientError> {
        self.composing = true;
        let mut chars: Vec<char> = self.preedit.chars().collect();
        let start = (chg_first.max(0) as usize).min(chars.len());
        let end = start.saturating_add(chg_len.max(0) as usize).min(chars.len());
        let replacement: Vec<char> = if status.contains(PreeditDrawStatus::NO_STRING) {
            Vec::new()
        } else {
            preedit_string.chars().collect()
        };
        chars.splice(start..end, replacement);
        self.preedit = chars.into_iter().collect();
        let caret_chars = (caret.max(0) as usize).min(self.preedit.chars().count());
        self.caret = self
            .preedit
            .char_indices()
            .nth(caret_chars)
            .map_or(self.preedit.len(), |(idx, _)| idx);
        let cursor = Some((self.caret, self.caret));
        self.events
            .push_back(XimEvent::Ime(Ime::Preedit(self.preedit.clone(), cursor)));
        Ok(())
    }

    fn handle_preedit_caret(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
        position: &mut i32,
        _direction: CaretDirection,
        _style: CaretStyle,
    ) -> Result<(), ClientError> {
        let count = self.preedit.chars().count();
        let target = ((*position).max(0) as usize).min(count);
        self.caret = self
            .preedit
            .char_indices()
            .nth(target)
            .map_or(self.preedit.len(), |(idx, _)| idx);
        self.events.push_back(XimEvent::Ime(Ime::Preedit(
            self.preedit.clone(),
            Some((self.caret, self.caret)),
        )));
        Ok(())
    }

    fn handle_preedit_done(
        &mut self,
        _client: &mut XimClient,
        _input_method_id: u16,
        _input_context_id: u16,
    ) -> Result<(), ClientError> {
        self.composing = false;
        self.preedit.clear();
        self.caret = 0;
        self.events
            .push_back(XimEvent::Ime(Ime::Preedit(String::new(), None)));
        Ok(())
    }
}

struct Watch {
    stream: Arc<UnixStream>,
    woken: Arc<AtomicBool>,
    resume: Sender<()>,
}

impl Watch {
    fn start(fd: BorrowedFd<'_>, proxy: EventLoopProxy<UserEvent>) -> io::Result<Self> {
        let stream = Arc::new(UnixStream::from(fd.try_clone_to_owned()?));
        let woken = Arc::new(AtomicBool::new(false));
        let (resume, resumed) = channel();
        let s = stream.clone();
        let w = woken.clone();
        std::thread::Builder::new()
            .name("forge-xim".to_string())
            .spawn(move || loop {
                if !poll_readable(s.as_fd(), None) {
                    continue;
                }
                w.store(true, Ordering::Release);
                let _ = proxy.send_event(UserEvent::XimWake);
                if resumed.recv().is_err() {
                    return;
                }
            })?;
        Ok(Self {
            stream,
            woken,
            resume,
        })
    }

    fn drained(&self) {
        if self.woken.swap(false, Ordering::AcqRel) {
            let _ = self.resume.send(());
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn poll_readable(fd: BorrowedFd<'_>, timeout: Option<Duration>) -> bool {
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = timeout.map_or(-1, |d| {
        d.as_micros().div_ceil(1000).try_into().unwrap_or(-1)
    });
    // SAFETY: `pfd` points to a valid stack `pollfd` for the duration of the call.
    unsafe { libc::poll(&raw mut pfd, 1, ms) > 0 }
}

struct XimConn {
    client: XimClient,
    handler: Handler,
    raw_keys: VecDeque<(KeyPressEvent, Instant)>,
    watch: Watch,
    last_spot: (i16, i16),
}

impl XimConn {
    fn open(window: Window, proxy: EventLoopProxy<UserEvent>) -> Option<Self> {
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let _ = conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::KEY_PRESS),
        );
        let _ = conn.flush();
        let watch = Watch::start(conn.stream().as_fd(), proxy).ok()?;
        let mut client = X11rbClient::init(conn, screen_num, None).ok()?;
        let mut handler = Handler::new(window);
        let mut raw_keys = VecDeque::new();

        let deadline = Instant::now() + OPEN_TIMEOUT;
        while handler.ic_id.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            if !poll_readable(client.conn().stream().as_fd(), Some(left)) {
                return None;
            }
            while let Some(ev) = client.conn().poll_for_event().ok().flatten() {
                if let Event::KeyPress(kp) = ev {
                    raw_keys.push_back((kp, Instant::now()));
                    continue;
                }
                let _ = client.filter_event(&ev, &mut handler);
            }
        }
        watch.drained();

        Some(Self {
            client,
            handler,
            raw_keys,
            watch,
            last_spot: (0, 0),
        })
    }

    fn drain(&mut self) -> Result<bool, ClientError> {
        let mut got = false;
        while let Some(ev) = self.client.conn().poll_for_event()? {
            got = true;
            if let Event::KeyPress(kp) = ev {
                if self.raw_keys.len() > 64 {
                    self.raw_keys.pop_front();
                }
                self.raw_keys.push_back((kp, Instant::now()));
                continue;
            }
            self.client.filter_event(&ev, &mut self.handler)?;
        }
        // Drop raw key events that are too old to belong to the current keypress.
        let stale = Duration::from_millis(250);
        while self
            .raw_keys
            .front()
            .is_some_and(|(_, at)| at.elapsed() > stale)
        {
            self.raw_keys.pop_front();
        }
        self.handler.clear_stale();
        self.watch.drained();
        Ok(got)
    }

    fn discard_key(&mut self) -> Result<(), ClientError> {
        self.drain()?;
        if self.raw_keys.is_empty()
            && poll_readable(self.client.conn().stream().as_fd(), Some(RAW_KEY_TIMEOUT))
        {
            self.drain()?;
        }
        let _ = self.raw_keys.pop_front();
        Ok(())
    }

    fn set_spot(&mut self, spot: (i16, i16)) -> Result<(), ClientError> {
        if spot == self.last_spot {
            return Ok(());
        }
        self.last_spot = spot;
        self.handler.spot = spot;
        let (Some(im), Some(ic)) = (self.handler.im_id, self.handler.ic_id) else {
            return Ok(());
        };
        let attrs = self
            .client
            .build_ic_attributes()
            .nested_list(AttributeName::PreeditAttributes, |b| {
                b.push(
                    AttributeName::SpotLocation,
                    Point {
                        x: spot.0,
                        y: spot.1,
                    },
                );
            })
            .build();
        self.client.set_ic_values(im, ic, attrs)?;
        let _ = self.client.conn().flush();
        Ok(())
    }

    fn set_focus(&mut self, focused: bool) -> Result<(), ClientError> {
        let (Some(im), Some(ic)) = (self.handler.im_id, self.handler.ic_id) else {
            return Ok(());
        };
        if focused {
            self.client.set_focus(im, ic)?;
        } else {
            self.client.unset_focus(im, ic)?;
        }
        let _ = self.client.conn().flush();
        Ok(())
    }

    fn forward_key(
        &mut self,
        event: &KeyEvent,
        mods: ModifiersState,
    ) -> Result<bool, ClientError> {
        if event.state != ElementState::Pressed {
            return Ok(false);
        }
        let (Some(im), Some(ic)) = (self.handler.im_id, self.handler.ic_id) else {
            return Ok(false);
        };
        self.drain()?;
        if self.raw_keys.is_empty()
            && poll_readable(self.client.conn().stream().as_fd(), Some(RAW_KEY_TIMEOUT))
        {
            self.drain()?;
        }
        let Some((kp, _)) = self.raw_keys.pop_front() else {
            return Ok(false);
        };
        self.handler.pending.push_back(PendingKey {
            detail: kp.detail,
            event: event.clone(),
            mods,
            sent_at: Instant::now(),
        });
        self.client
            .forward_event(im, ic, ForwardEventFlag::empty(), &kp)?;
        let _ = self.client.conn().flush();
        Ok(true)
    }
}

#[derive(Default)]
struct State {
    conn: Option<XimConn>,
    retry_at: Option<Instant>,
}

impl State {
    fn fail(&mut self) {
        self.conn = None;
        self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
    }
}

static XIM: OnceLock<Mutex<State>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, State> {
    XIM.get_or_init(|| Mutex::new(State::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Ensures the XIM connection is open and updates the candidate window spot location.
/// Returns `true` when `zed-xim` is actively handling X11 IME (so `winit` IME is kept disabled).
pub fn sync_spot(
    window: &WinitWindow,
    proxy: &EventLoopProxy<UserEvent>,
    cursor_rect: Rect,
) -> bool {
    let Some(xid) = super::x11_window_id(window) else {
        return false;
    };
    let scale = window.scale_factor();
    let spot = (
        (cursor_rect.x as f64 * scale)
            .round()
            .clamp(0.0, f64::from(i16::MAX)) as i16,
        ((cursor_rect.y + cursor_rect.h) as f64 * scale)
            .round()
            .clamp(0.0, f64::from(i16::MAX)) as i16,
    );
    let mut state = lock();
    if state.conn.is_none() {
        if state.retry_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        match XimConn::open(xid, proxy.clone()) {
            Some(conn) => {
                state.conn = Some(conn);
                state.retry_at = None;
                window.set_ime_allowed(false);
            }
            None => {
                state.fail();
                return false;
            }
        }
    }
    if let Some(conn) = state.conn.as_mut()
        && conn.set_spot(spot).is_err()
    {
        state.fail();
        return false;
    }
    true
}

pub fn set_focus(window: &WinitWindow, focused: bool) {
    if super::x11_window_id(window).is_none() {
        return;
    }
    let mut state = lock();
    if let Some(conn) = state.conn.as_mut()
        && conn.set_focus(focused).is_err()
    {
        state.fail();
    }
}

pub fn discard_key(window: &WinitWindow) {
    if super::x11_window_id(window).is_none() {
        return;
    }
    let mut state = lock();
    if let Some(conn) = state.conn.as_mut()
        && conn.discard_key().is_err()
    {
        state.fail();
    }
}

pub fn forward_key(window: &WinitWindow, event: &KeyEvent, mods: ModifiersState) -> bool {
    if super::x11_window_id(window).is_none() {
        return false;
    }
    let mut state = lock();
    let Some(conn) = state.conn.as_mut() else {
        return false;
    };
    match conn.forward_key(event, mods) {
        Ok(handed) => handed,
        Err(_) => {
            state.fail();
            false
        }
    }
}

pub fn drain_events() -> Vec<XimEvent> {
    let mut state = lock();
    let Some(conn) = state.conn.as_mut() else {
        return Vec::new();
    };
    if conn.drain().is_err() {
        state.fail();
        return Vec::new();
    }
    conn.handler.events.drain(..).collect()
}
