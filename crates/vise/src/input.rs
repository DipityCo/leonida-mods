use crate::sys;

/// A key: a Windows virtual-key code (`VK_*`). The usual ones are named
/// here; `Key(code)` is any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(pub u32);

macro_rules! keys {
    ($($name:ident = $code:literal),* $(,)?) => {
        impl Key {
            $(pub const $name: Self = Self($code);)*
        }
    };
}

keys! {
    BACKSPACE = 0x08, TAB = 0x09, ENTER = 0x0D, ESCAPE = 0x1B, SPACE = 0x20,
    PAGE_UP = 0x21, PAGE_DOWN = 0x22, END = 0x23, HOME = 0x24,
    LEFT = 0x25, UP = 0x26, RIGHT = 0x27, DOWN = 0x28,
    INSERT = 0x2D, DELETE = 0x2E,
    DIGIT_0 = 0x30, DIGIT_1 = 0x31, DIGIT_2 = 0x32, DIGIT_3 = 0x33, DIGIT_4 = 0x34,
    DIGIT_5 = 0x35, DIGIT_6 = 0x36, DIGIT_7 = 0x37, DIGIT_8 = 0x38, DIGIT_9 = 0x39,
    A = 0x41, B = 0x42, C = 0x43, D = 0x44, E = 0x45, F = 0x46, G = 0x47,
    H = 0x48, I = 0x49, J = 0x4A, K = 0x4B, L = 0x4C, M = 0x4D, N = 0x4E,
    O = 0x4F, P = 0x50, Q = 0x51, R = 0x52, S = 0x53, T = 0x54, U = 0x55,
    V = 0x56, W = 0x57, X = 0x58, Y = 0x59, Z = 0x5A,
    NUMPAD_0 = 0x60, NUMPAD_1 = 0x61, NUMPAD_2 = 0x62, NUMPAD_3 = 0x63, NUMPAD_4 = 0x64,
    NUMPAD_5 = 0x65, NUMPAD_6 = 0x66, NUMPAD_7 = 0x67, NUMPAD_8 = 0x68, NUMPAD_9 = 0x69,
    NUMPAD_MULTIPLY = 0x6A, NUMPAD_ADD = 0x6B, NUMPAD_SUBTRACT = 0x6D,
    NUMPAD_DECIMAL = 0x6E, NUMPAD_DIVIDE = 0x6F,
    F1 = 0x70, F2 = 0x71, F3 = 0x72, F4 = 0x73, F5 = 0x74, F6 = 0x75,
    F7 = 0x76, F8 = 0x77, F9 = 0x78, F10 = 0x79, F11 = 0x7A, F12 = 0x7B,
}

/// One key press or release in the game window, delivered to
/// [`KeyboardPlugin::key`](crate::KeyboardPlugin::key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub down: bool,
    /// `sys::VISE_KEY_MOD_*` bits.
    pub modifiers: u32,
}

impl KeyEvent {
    #[must_use]
    pub const fn shift(&self) -> bool {
        self.modifiers & sys::VISE_KEY_MOD_SHIFT != 0
    }

    #[must_use]
    pub const fn ctrl(&self) -> bool {
        self.modifiers & sys::VISE_KEY_MOD_CTRL != 0
    }

    #[must_use]
    pub const fn alt(&self) -> bool {
        self.modifiers & sys::VISE_KEY_MOD_ALT != 0
    }

    /// Auto-repeat while the key is held.
    #[must_use]
    pub const fn repeat(&self) -> bool {
        self.modifiers & sys::VISE_KEY_MOD_REPEAT != 0
    }

    /// A fresh press (not a release or auto-repeat) of `hotkey`'s key with
    /// exactly its modifiers held.
    #[must_use]
    pub fn is(&self, hotkey: Hotkey) -> bool {
        self.down
            && !self.repeat()
            && self.key == hotkey.key
            && self.ctrl() == hotkey.ctrl
            && self.shift() == hotkey.shift
            && self.alt() == hotkey.alt
    }
}

/// A key with the modifiers that must be held, e.g.
/// `Hotkey::ctrl_shift(Key::M)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Hotkey {
    /// `key` with no modifiers.
    #[must_use]
    pub const fn new(key: Key) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
            alt: false,
        }
    }

    #[must_use]
    pub const fn ctrl_shift(key: Key) -> Self {
        Self::new(key).with_ctrl().with_shift()
    }

    #[must_use]
    pub const fn with_ctrl(self) -> Self {
        Self { ctrl: true, ..self }
    }

    #[must_use]
    pub const fn with_shift(self) -> Self {
        Self {
            shift: true,
            ..self
        }
    }

    #[must_use]
    pub const fn with_alt(self) -> Self {
        Self { alt: true, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_keys_are_their_virtual_key_codes() {
        // Letters and digits are their uppercase ASCII codes.
        assert_eq!(Key::A, Key(u32::from(b'A')));
        assert_eq!(Key::M, Key(u32::from(b'M')));
        assert_eq!(Key::Z, Key(u32::from(b'Z')));
        assert_eq!(Key::DIGIT_0, Key(u32::from(b'0')));
        assert_eq!(Key::DIGIT_9, Key(u32::from(b'9')));
        assert_eq!(
            Key::NUMPAD_SUBTRACT,
            Key(u32::from(b'm')),
            "what b'm' meant"
        );
        assert_eq!((Key::F1, Key::F12), (Key(0x70), Key(0x7B)));
    }

    #[test]
    fn chords_want_exactly_their_modifiers() {
        let (ctrl, shift) = (sys::VISE_KEY_MOD_CTRL, sys::VISE_KEY_MOD_SHIFT);
        let press = |modifiers| KeyEvent {
            key: Key::M,
            down: true,
            modifiers,
        };
        let hotkey = Hotkey::ctrl_shift(Key::M);
        assert!(press(ctrl | shift).is(hotkey));
        assert!(!press(ctrl).is(hotkey));
        assert!(!press(ctrl | shift | sys::VISE_KEY_MOD_ALT).is(hotkey));
        assert!(!press(ctrl | shift | sys::VISE_KEY_MOD_REPEAT).is(hotkey));
        assert!(press(ctrl | shift | sys::VISE_KEY_MOD_ALT).is(hotkey.with_alt()));
        assert!(press(0).is(Hotkey::new(Key::M)));
        assert!(!press(0).is(Hotkey::new(Key::N)));
    }
}
