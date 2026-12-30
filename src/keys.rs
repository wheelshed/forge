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
            NamedKey::Escape => Some(if alt_only {
                b"\x1b\x1b".to_vec()
            } else {
                b"\x1b".to_vec()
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
        '^' | '6' => Some(0x1e),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_codes_and_paste() {
        assert_eq!(ctrl_byte('c'), Some(0x03));
        assert_eq!(ctrl_byte('C'), Some(0x03));
        assert_eq!(ctrl_byte('d'), Some(0x04));
        assert_eq!(ctrl_byte('['), Some(0x1b));
        assert_eq!(encode_paste("a\nb", false), b"a\rb");
        assert_eq!(encode_paste("a\x1bb", true), b"\x1b[200~ab\x1b[201~");
    }
}
