//! Renderer-neutral key and mouse input. Each client converts its toolkit's
//! events into these types at its own boundary.
//!
//! Only the keys and pointer events the client logic reads are modelled.
//! Anything a toolkit reports that is not modelled here must be converted to
//! [`Key::Other`] or [`MouseKind::Other`]; it must never be mapped onto a real
//! key.

/// A logical key. `Char` carries the character exactly as the toolkit reports
/// it (so shifted letters arrive as uppercase characters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Delete,
    Tab,
    /// Shift+Tab as reported by toolkits that give it its own key.
    BackTab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Any key the client does not interpret.
    Other,
}

/// Modifier state accompanying a key. Each flag is independent; no flag
/// implies another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// The platform "super" / command / windows key.
    pub super_key: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        shift: false,
        control: false,
        alt: false,
        super_key: false,
    };

    /// True when Control, Alt or Super is held (Shift alone does not count).
    pub fn control_alt_or_super(self) -> bool {
        self.control || self.alt || self.super_key
    }

    /// True when Alt or Shift is held.
    pub fn alt_or_shift(self) -> bool {
        self.alt || self.shift
    }
}

/// A key press: the key and the modifiers held with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    pub code: Key,
    pub modifiers: Modifiers,
}

impl KeyInput {
    pub const fn new(code: Key, modifiers: Modifiers) -> Self {
        Self { code, modifiers }
    }

    /// A key with no modifiers held.
    pub const fn plain(code: Key) -> Self {
        Self::new(code, Modifiers::NONE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The pointer events the client interprets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseKind {
    Down(MouseButton),
    Up(MouseButton),
    Drag(MouseButton),
    ScrollUp,
    ScrollDown,
    /// Any pointer event the client does not interpret (moves, horizontal
    /// scrolls and so on).
    Other,
}

/// A pointer event at a cell position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MouseInput {
    pub kind: MouseKind,
    pub column: u16,
    pub row: u16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_helpers_match_their_names() {
        let none = Modifiers::NONE;
        assert!(!none.control_alt_or_super() && !none.alt_or_shift());
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        assert!(!shift.control_alt_or_super() && shift.alt_or_shift());
        let sup = Modifiers {
            super_key: true,
            ..Modifiers::NONE
        };
        assert!(sup.control_alt_or_super() && !sup.alt_or_shift());
        assert_eq!(KeyInput::plain(Key::Esc).modifiers, Modifiers::NONE);
    }
}
