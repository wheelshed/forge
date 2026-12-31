//! xterm / VT key encoder modeled after ELYTerminal (`src/term/keys/legacy.rs`).

use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Encodes a `winit` key press into bytes to write to the PTY.
/// Returns `None` when the key does not emit terminal input (e.g., bare modifier keys).
pub fn encode_key(event: &KeyEvent, mods: ModifiersState, app_cursor: bool) -> Option<Vec<u8>> {
    let shift = mods.shift_key();
    let ctrl = mods.control_key();
    let alt = mods.alt_key();
    let super_key = mods.super_key();

    if super_key {
        return None;
    }

    let xterm_mod = 1
        + u8::from(shift)
        + if alt { 2 } else { 0 }
        + if ctrl { 4 } else { 0 };
    let modified = xterm_mod > 1;
    let alt_only = xterm_mod == 3;

    let cursor = |end: char| -> Vec<u8> {
        match (modified, app_cursor) {
            (true, _) => format!("\x1b[1;{xterm_mod}{end}").into_bytes(),
            (false, true) => format!("\x1bO{end}").into_bytes(),
            (false, false) => format!("\x1b[{end}").into_bytes(),
        }
    };
    let tilde = |n: u32| -> Vec<u8> {
        if modified {
            format!("\x1b[{n};{xterm_mod}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let ss3 = |end: char| -> Vec<u8> {
        if modified {
            format!("\x1b[1;{xterm_mod}{end}").into_bytes()
        } else {
            format!("\x1bO{end}").into_bytes()
        }
    };

    match &event.logical_key {
        Key::Named(named) => match named {
            NamedKey::ArrowUp => Some(cursor('A')),
            NamedKey::ArrowDown => Some(cursor('B')),
            NamedKey::ArrowRight => Some(cursor('C')),
            NamedKey::ArrowLeft => Some(cursor('D')),
            NamedKey::Home => Some(cursor('H')),
            NamedKey::End => Some(cursor('F')),
            NamedKey::Insert => Some(tilde(2)),
            NamedKey::Delete => Some(tilde(3)),
            NamedKey::PageUp => Some(tilde(5)),
            NamedKey::PageDown => Some(tilde(6)),
            NamedKey::F1 => Some(ss3('P')),
            NamedKey::F2 => Some(ss3('Q')),
            NamedKey::F3 => Some(if modified { tilde(13) } else { ss3('R') }),
            NamedKey::F4 => Some(ss3('S')),
            NamedKey::F5 => Some(tilde(15)),
            NamedKey::F6 => Some(tilde(17)),
            NamedKey::F7 => Some(tilde(18)),
            NamedKey::F8 => Some(tilde(19)),
            NamedKey::F9 => Some(tilde(20)),
            NamedKey::F10 => Some(tilde(21)),
            NamedKey::F11 => Some(tilde(23)),
            NamedKey::F12 => Some(tilde(24)),
            NamedKey::Enter => Some(if !modified {
                b"\r".to_vec()
            } else if alt_only {
                b"\x1b\r".to_vec()
            } else {
                format!("\x1b[27;{xterm_mod};13~").into_bytes()
            }),
            NamedKey::Tab => Some(if !modified {
                b"\t".to_vec()
            } else if xterm_mod == 2 {
                b"\x1b[Z".to_vec()
            } else if alt_only {
                b"\x1b\t".to_vec()
            } else {
                format!("\x1b[27;{xterm_mod};9~").into_bytes()
            }),
            NamedKey::Escape => Some(if !modified {
                b"\x1b".to_vec()
            } else if alt_only {
                b"\x1b\x1b".to_vec()
            } else {
                format!("\x1b[27;{xterm_mod};27~").into_bytes()
            }),
            NamedKey::Backspace => {
                let b = if ctrl { 0x08 } else { 0x7f };
                Some(if alt { vec![0x1b, b] } else { vec![b] })
            }
            NamedKey::Space => {
                if ctrl {
                    Some(if alt { vec![0x1b, 0x00] } else { vec![0x00] })
                } else if alt {
                    Some(b"\x1b ".to_vec())
                } else {
                    Some(b" ".to_vec())
                }
            }
            _ => None,
        },
        Key::Character(s) => {
            if ctrl {
                let ch = s.chars().next()?;
                if let Some(byte) = ctrl_byte(ch) {
                    return Some(if alt { vec![0x1b, byte] } else { vec![byte] });
                }
            }
            if alt {
                let mut out = vec![0x1b];
                if let Some(text) = event.text.as_deref()
                    && !text.is_empty()
                {
                    out.extend_from_slice(text.as_bytes());
                } else {
                    out.extend_from_slice(s.as_bytes());
                }
                return Some(out);
            }
            if let Some(text) = event.text.as_deref()
                && !text.is_empty()
            {
                return Some(text.as_bytes().to_vec());
            }
            if !s.is_empty() {
                return Some(s.as_bytes().to_vec());
            }
            None
        }
        _ => event
            .text
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| t.as_bytes().to_vec()),
    }
}

fn ctrl_byte(ch: char) -> Option<u8> {
    match ch {
        '@' | ' ' | '2' => Some(0x00),
        'a'..='z' => Some((ch as u8) - b'a' + 1),
        'A'..='Z' => Some((ch as u8) - b'A' + 1),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' | '~' => Some(0x1e),
        '_' | '/' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// Formats clipboard text for pasting into a terminal (matching ELYTerminal/Alacritty).
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        let sanitized = text.replace(['\x1b', '\x03'], "");
        format!("\x1b[200~{sanitized}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// POSIX-quotes a dropped filesystem path for pasting into a shell prompt (aligned with ELYTerminal).
pub fn shell_quote_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    let safe = !raw.is_empty()
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b':'));
    if safe {
        format!("{raw} ")
    } else {
        format!("'{}' ", raw.replace('\'', "'\\''"))
    }
}

/// Mouse button codes for terminal mouse reporting (aligned with ELYTerminal `src/term/mouse.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermMouseGesture {
    Press,
    Release,
    Motion,
}

/// Encodes a mouse event for PTY programs that enabled xterm mouse tracking (modes 1000/1002/1003,
/// with SGR 1006, UTF-8 1005, or X10 encoding).
pub fn encode_mouse(
    button: Option<TermMouseButton>,
    gesture: TermMouseGesture,
    cell: (usize, usize),
    mods: ModifiersState,
    mode: alacritty_terminal::term::TermMode,
) -> Option<Vec<u8>> {
    use alacritty_terminal::term::TermMode;

    let wanted = if mode.contains(TermMode::MOUSE_MOTION) {
        true
    } else if mode.contains(TermMode::MOUSE_DRAG) {
        gesture != TermMouseGesture::Motion || button.is_some()
    } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
        gesture != TermMouseGesture::Motion
    } else {
        false
    };
    if !wanted {
        return None;
    }

    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let mut code: u32 = match button {
        None => 3,
        Some(_) if gesture == TermMouseGesture::Release && !sgr => 3,
        Some(TermMouseButton::Left) => 0,
        Some(TermMouseButton::Middle) => 1,
        Some(TermMouseButton::Right) => 2,
        Some(TermMouseButton::WheelUp) => 64,
        Some(TermMouseButton::WheelDown) => 65,
    };
    code += 4 * u32::from(mods.shift_key())
        + 8 * u32::from(mods.alt_key())
        + 16 * u32::from(mods.control_key());
    if gesture == TermMouseGesture::Motion {
        code += 32;
    }

    let col = cell.0 + 1;
    let row = cell.1 + 1;
    if sgr {
        let end = if gesture == TermMouseGesture::Release {
            'm'
        } else {
            'M'
        };
        return Some(format!("\x1b[<{code};{col};{row}{end}").into_bytes());
    }

    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let limit = if utf8 { 0x7FF - 32 } else { 0xFF - 32 };
    if col > limit || row > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(8);
    bytes.extend_from_slice(b"\x1b[M");
    bytes.push((32 + code) as u8);
    for v in [col, row] {
        let encoded = 32 + v as u32;
        if utf8 {
            let mut buf = [0u8; 4];
            if let Some(ch) = char::from_u32(encoded) {
                bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
        } else {
            bytes.push(encoded as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::term::TermMode;

    #[test]
    fn ctrl_codes_and_paste() {
        assert_eq!(ctrl_byte('c'), Some(0x03));
        assert_eq!(ctrl_byte('C'), Some(0x03));
        assert_eq!(ctrl_byte('d'), Some(0x04));
        assert_eq!(ctrl_byte('['), Some(0x1b));
        assert_eq!(ctrl_byte('~'), Some(0x1e));
        assert_eq!(encode_paste("a\nb", false), b"a\rb");
        assert_eq!(encode_paste("a\x1bb", true), b"\x1b[200~ab\x1b[201~");
        assert_eq!(
            shell_quote_path(std::path::Path::new("/tmp/foo.txt")),
            "/tmp/foo.txt "
        );
        assert_eq!(
            shell_quote_path(std::path::Path::new("/tmp/my file's.txt")),
            "'/tmp/my file'\\''s.txt' "
        );
    }

    #[test]
    fn mouse_sgr_and_x10_encoding() {
        let sgr = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
        assert_eq!(
            encode_mouse(
                Some(TermMouseButton::Left),
                TermMouseGesture::Press,
                (4, 2),
                ModifiersState::empty(),
                sgr,
            ),
            Some(b"\x1b[<0;5;3M".to_vec())
        );
        assert_eq!(
            encode_mouse(
                Some(TermMouseButton::Left),
                TermMouseGesture::Release,
                (4, 2),
                ModifiersState::empty(),
                sgr,
            ),
            Some(b"\x1b[<0;5;3m".to_vec())
        );
        assert_eq!(
            encode_mouse(
                Some(TermMouseButton::WheelUp),
                TermMouseGesture::Press,
                (0, 0),
                ModifiersState::CONTROL,
                sgr,
            ),
            Some(b"\x1b[<80;1;1M".to_vec())
        );
        let x10 = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(
            encode_mouse(
                Some(TermMouseButton::Left),
                TermMouseGesture::Press,
                (0, 0),
                ModifiersState::empty(),
                x10,
            ),
            Some(b"\x1b[M !!".to_vec())
        );
        assert_eq!(
            encode_mouse(
                None,
                TermMouseGesture::Motion,
                (1, 1),
                ModifiersState::empty(),
                x10,
            ),
            None
        );
    }
}
