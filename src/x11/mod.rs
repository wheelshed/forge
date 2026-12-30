//! Linux X11 helpers and async XIM client for Fcitx Chinese IME.

pub mod xim;

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Returns the X11 Window XID, or `None` on Wayland / non-X11 windows.
pub fn x11_window_id(window: &Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}
