//! Converts crossterm events into the renderer-neutral types in
//! `bloom_client::input`. Plain functions, because both sides of a `From` impl
//! would be foreign types.
//!
//! Anything the client logic does not interpret maps to `Other`, never to a
//! real key. Key kind (press/repeat/release) and key state are not read by the
//! client and are not carried over.

use bloom_client::input::{Key, KeyInput, Modifiers, MouseButton, MouseKind};
use crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers, MouseEventKind};

pub fn key_input(event: KeyEvent) -> KeyInput {
    KeyInput {
        code: key(event.code),
        modifiers: modifiers(event.modifiers),
    }
}

fn key(code: KeyCode) -> Key {
    match code {
        KeyCode::Char(character) => Key::Char(character),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => Key::Other,
    }
}

fn modifiers(modifiers: KeyModifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.contains(KeyModifiers::SHIFT),
        control: modifiers.contains(KeyModifiers::CONTROL),
        alt: modifiers.contains(KeyModifiers::ALT),
        super_key: modifiers.contains(KeyModifiers::SUPER),
    }
}

pub fn mouse_kind(kind: MouseEventKind) -> MouseKind {
    match kind {
        MouseEventKind::Down(button) => MouseKind::Down(mouse_button(button)),
        MouseEventKind::Up(button) => MouseKind::Up(mouse_button(button)),
        MouseEventKind::Drag(button) => MouseKind::Drag(mouse_button(button)),
        MouseEventKind::ScrollUp => MouseKind::ScrollUp,
        MouseEventKind::ScrollDown => MouseKind::ScrollDown,
        _ => MouseKind::Other,
    }
}

fn mouse_button(button: event::MouseButton) -> MouseButton {
    match button {
        event::MouseButton::Left => MouseButton::Left,
        event::MouseButton::Right => MouseButton::Right,
        event::MouseButton::Middle => MouseButton::Middle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(code: KeyCode, mods: KeyModifiers) -> KeyInput {
        key_input(KeyEvent::new(code, mods))
    }

    #[test]
    fn every_modelled_key_code_converts() {
        let cases = [
            (KeyCode::Char('a'), Key::Char('a')),
            (KeyCode::Char('A'), Key::Char('A')),
            (KeyCode::Char(' '), Key::Char(' ')),
            (KeyCode::Enter, Key::Enter),
            (KeyCode::Esc, Key::Esc),
            (KeyCode::Backspace, Key::Backspace),
            (KeyCode::Delete, Key::Delete),
            (KeyCode::Tab, Key::Tab),
            (KeyCode::BackTab, Key::BackTab),
            (KeyCode::Left, Key::Left),
            (KeyCode::Right, Key::Right),
            (KeyCode::Up, Key::Up),
            (KeyCode::Down, Key::Down),
            (KeyCode::Home, Key::Home),
            (KeyCode::End, Key::End),
            (KeyCode::PageUp, Key::PageUp),
            (KeyCode::PageDown, Key::PageDown),
        ];
        for (code, expected) in cases {
            let converted = convert(code, KeyModifiers::NONE);
            assert_eq!(converted.code, expected, "{code:?}");
            assert_eq!(converted.modifiers, Modifiers::NONE, "{code:?}");
        }
    }

    #[test]
    fn unsupported_keys_map_to_other() {
        for code in [
            KeyCode::F(1),
            KeyCode::F(12),
            KeyCode::Insert,
            KeyCode::Null,
            KeyCode::CapsLock,
            KeyCode::Menu,
            KeyCode::KeypadBegin,
        ] {
            assert_eq!(
                convert(code, KeyModifiers::NONE).code,
                Key::Other,
                "{code:?}"
            );
        }
    }

    #[test]
    fn each_modifier_converts_independently() {
        let flags = [
            (KeyModifiers::SHIFT, "shift"),
            (KeyModifiers::CONTROL, "control"),
            (KeyModifiers::ALT, "alt"),
            (KeyModifiers::SUPER, "super"),
        ];
        for (flag, name) in flags {
            let m = convert(KeyCode::Char('x'), flag).modifiers;
            let set = [
                ("shift", m.shift),
                ("control", m.control),
                ("alt", m.alt),
                ("super", m.super_key),
            ];
            for (set_name, value) in set {
                assert_eq!(value, set_name == name, "{name} -> {set_name}");
            }
        }
    }

    #[test]
    fn modifier_combinations_the_app_checks_convert() {
        let both = convert(
            KeyCode::Char('z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(both.modifiers.control && both.modifiers.shift);
        assert!(!both.modifiers.alt && !both.modifiers.super_key);

        let command = convert(
            KeyCode::Char('o'),
            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
        );
        assert!(command.modifiers.control_alt_or_super());

        let newline = convert(KeyCode::Enter, KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert!(newline.modifiers.alt && newline.modifiers.shift);
        assert!(newline.modifiers.alt_or_shift());

        let shifted_enter = convert(KeyCode::Enter, KeyModifiers::SHIFT);
        assert!(shifted_enter.modifiers.alt_or_shift());
        assert!(!shifted_enter.modifiers.control_alt_or_super());
    }

    #[test]
    fn shifted_characters_and_back_tab_keep_their_shape() {
        let upper = convert(
            KeyCode::Char('Z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(upper.code, Key::Char('Z'));
        assert!(upper.modifiers.shift);
        // BackTab stays BackTab and is not rewritten into Shift+Tab.
        let back_tab = convert(KeyCode::BackTab, KeyModifiers::SHIFT);
        assert_eq!(back_tab.code, Key::BackTab);
        assert!(back_tab.modifiers.shift);
        let tab = convert(KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(tab.code, Key::Tab);
        assert!(!tab.modifiers.shift);
    }

    #[test]
    fn unmodelled_modifiers_are_dropped() {
        let m = convert(KeyCode::Char('x'), KeyModifiers::HYPER | KeyModifiers::META).modifiers;
        assert_eq!(m, Modifiers::NONE);
    }

    #[test]
    fn every_mouse_kind_and_button_converts() {
        let buttons = [
            (event::MouseButton::Left, MouseButton::Left),
            (event::MouseButton::Right, MouseButton::Right),
            (event::MouseButton::Middle, MouseButton::Middle),
        ];
        for (from, to) in buttons {
            assert_eq!(mouse_kind(MouseEventKind::Down(from)), MouseKind::Down(to));
            assert_eq!(mouse_kind(MouseEventKind::Up(from)), MouseKind::Up(to));
            assert_eq!(mouse_kind(MouseEventKind::Drag(from)), MouseKind::Drag(to));
        }
        assert_eq!(mouse_kind(MouseEventKind::ScrollUp), MouseKind::ScrollUp);
        assert_eq!(
            mouse_kind(MouseEventKind::ScrollDown),
            MouseKind::ScrollDown
        );
    }

    #[test]
    fn unsupported_mouse_kinds_map_to_other() {
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::ScrollLeft,
            MouseEventKind::ScrollRight,
        ] {
            assert_eq!(mouse_kind(kind), MouseKind::Other, "{kind:?}");
        }
    }
}
