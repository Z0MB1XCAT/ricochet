//! Turns key presses into what programs expect to receive.

use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Encodes a key that is not plain text. `app_cursor` is the mode full-screen
/// programs switch on to tell arrow keys apart.
pub fn encode(key: &Key, mods: ModifiersState, app_cursor: bool) -> Option<String> {
    let (shift, alt, ctrl) = (mods.shift_key(), mods.alt_key(), mods.control_key());
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);

    let named = match key {
        Key::Named(named) => named,
        Key::Character(text) => {
            let c = text.chars().next()?;
            let code = match c.to_ascii_lowercase() {
                c @ 'a'..='z' if ctrl => Some(c as u8 - b'a' + 1),
                '[' | '3' if ctrl => Some(0x1b),
                '\\' | '4' if ctrl => Some(0x1c),
                ']' | '5' if ctrl => Some(0x1d),
                '6' if ctrl => Some(0x1e),
                '/' | '-' | '_' | '7' if ctrl => Some(0x1f),
                '2' | '@' if ctrl => Some(0),
                _ => None,
            };
            let escape = if alt { "\x1b" } else { "" };
            return match code {
                Some(code) => Some(format!("{escape}{}", char::from(code))),
                None if alt && !ctrl => Some(format!("{escape}{text}")),
                None => None,
            };
        }
        _ => return None,
    };

    let cursor = |letter: char| {
        Some(match modifier {
            1 if app_cursor => format!("\x1bO{letter}"),
            1 => format!("\x1b[{letter}"),
            m => format!("\x1b[1;{m}{letter}"),
        })
    };
    let function = |letter: char| {
        Some(if modifier == 1 {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[1;{modifier}{letter}")
        })
    };
    let tilde = |number: u8| {
        Some(if modifier == 1 {
            format!("\x1b[{number}~")
        } else {
            format!("\x1b[{number};{modifier}~")
        })
    };
    match named {
        NamedKey::ArrowUp => cursor('A'),
        NamedKey::ArrowDown => cursor('B'),
        NamedKey::ArrowRight => cursor('C'),
        NamedKey::ArrowLeft => cursor('D'),
        NamedKey::Home => cursor('H'),
        NamedKey::End => cursor('F'),
        NamedKey::Insert => tilde(2),
        NamedKey::Delete => tilde(3),
        NamedKey::PageUp => tilde(5),
        NamedKey::PageDown => tilde(6),
        NamedKey::F1 => function('P'),
        NamedKey::F2 => function('Q'),
        NamedKey::F3 => function('R'),
        NamedKey::F4 => function('S'),
        NamedKey::F5 => tilde(15),
        NamedKey::F6 => tilde(17),
        NamedKey::F7 => tilde(18),
        NamedKey::F8 => tilde(19),
        NamedKey::F9 => tilde(20),
        NamedKey::F10 => tilde(21),
        NamedKey::F11 => tilde(23),
        NamedKey::F12 => tilde(24),
        NamedKey::Tab if shift => Some("\x1b[Z".into()),
        NamedKey::Tab => Some("\t".into()),
        // These have no traditional encoding with modifiers.
        NamedKey::Enter if modifier > 1 => Some(press(13, '\r', mods)),
        NamedKey::Space if ctrl => Some(press(32, if alt { ' ' } else { '\0' }, mods)),
        NamedKey::Space if alt => Some("\x1b ".into()),
        NamedKey::Backspace if ctrl => Some(press(8, '\x7f', mods)),
        NamedKey::Backspace if alt => Some("\x1b\x7f".into()),
        _ => None,
    }
}

/// A key press in the form ConPTY accepts for any key, pressed then released.
fn press(virtual_key: u8, c: char, mods: ModifiersState) -> String {
    let state = 0x10 * u32::from(mods.shift_key())
        + 0x08 * u32::from(mods.control_key())
        + 0x02 * u32::from(mods.alt_key());
    let c = u32::from(c);
    format!("\x1b[{virtual_key};0;{c};1;{state};1_\x1b[{virtual_key};0;{c};0;{state};1_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(key: NamedKey, mods: ModifiersState, app: bool) -> Option<String> {
        encode(&Key::Named(key), mods, app)
    }

    #[test]
    fn arrows() {
        let none = ModifiersState::empty();
        assert_eq!(named(NamedKey::ArrowUp, none, false).unwrap(), "\x1b[A");
        assert_eq!(named(NamedKey::ArrowUp, none, true).unwrap(), "\x1bOA");
        assert_eq!(named(NamedKey::ArrowLeft, ModifiersState::CONTROL, true).unwrap(), "\x1b[1;5D");
    }

    #[test]
    fn letters() {
        let key = |s: &str, mods| encode(&Key::Character(s.into()), mods, false);
        assert_eq!(key("c", ModifiersState::CONTROL).unwrap(), "\x03");
        assert_eq!(key("b", ModifiersState::ALT).unwrap(), "\x1bb");
        assert_eq!(key("a", ModifiersState::empty()), None);
    }

    #[test]
    fn modified_enter() {
        assert_eq!(named(NamedKey::Enter, ModifiersState::empty(), false), None);
        assert!(
            named(NamedKey::Enter, ModifiersState::SHIFT, false)
                .unwrap()
                .starts_with("\x1b[13;0;13;1;16;1_")
        );
    }
}
