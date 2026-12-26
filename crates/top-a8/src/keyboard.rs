// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS keyboard panel and its six-bit POKEY scan connector.
//!
//! The low three scan bits select the KR1 column, and the high three select
//! the driven row. The additional column reaches KR2. Control, Shift and
//! Break connect that column to rows 0, 2 and 6 respectively.
//!
//! 1. Switches have no diodes. A selected row can reach either sense
//!    column through any chain of closed switches, including via KR2.
//! 2. Help is fitted on the detachable panel. The two Shift keys share one contact.
//! 3. An unplugged XEGS panel opens both returns. POKEY owns debounce,
//!    modifier sampling, KBCODE and IRQs.
//!
//! References: ADR-0039 §3, the keyboard panel note in `top-machine-a8/src/lib.rs`,
//! and the computer keyboard note in `top-pokey/src/lib.rs`.

macro_rules! matrix_contacts {
    ($($key:ident = $code:literal,)+) => {
        /// Ordinary physical matrix contacts, encoded by their row and column.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u8)]
        pub enum Key {
            $($key = $code,)+
        }

        impl Key {
            /// Decode a scan position only if the XEGS has a switch there.
            #[must_use]
            pub const fn from_scan_code(code: u8) -> Option<Self> {
                match code {
                    $($code => Some(Self::$key),)+
                    _ => None,
                }
            }

            const FITTED: u64 = 0 $(| (1 << $code))+;
        }
    };
}

matrix_contacts! {
    L = 0x00,
    J = 0x01,
    Semicolon = 0x02,
    K = 0x05,
    Plus = 0x06,
    Asterisk = 0x07,
    O = 0x08,
    P = 0x0a,
    U = 0x0b,
    Return = 0x0c,
    I = 0x0d,
    Minus = 0x0e,
    Equals = 0x0f,
    V = 0x10,
    Help = 0x11,
    C = 0x12,
    B = 0x15,
    X = 0x16,
    Z = 0x17,
    Digit4 = 0x18,
    Digit3 = 0x1a,
    Digit6 = 0x1b,
    Escape = 0x1c,
    Digit5 = 0x1d,
    Digit2 = 0x1e,
    Digit1 = 0x1f,
    Comma = 0x20,
    Space = 0x21,
    Period = 0x22,
    N = 0x23,
    M = 0x25,
    Slash = 0x26,
    Inverse = 0x27,
    R = 0x28,
    E = 0x2a,
    Y = 0x2b,
    Tab = 0x2c,
    T = 0x2d,
    W = 0x2e,
    Q = 0x2f,
    Digit9 = 0x30,
    Digit0 = 0x32,
    Digit7 = 0x33,
    Backspace = 0x34,
    Digit8 = 0x35,
    LessThan = 0x36,
    GreaterThan = 0x37,
    F = 0x38,
    H = 0x39,
    D = 0x3a,
    Caps = 0x3c,
    G = 0x3d,
    S = 0x3e,
    A = 0x3f,
}

/// Contacts in the shared KR2 column, encoded by row number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Modifier {
    Control = 0,
    Shift = 2,
    Break = 6,
}

/// Held switches in the eight rows of the physical matrix.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
struct KeyboardMatrix {
    #[id(1)]
    keys: u64,
    #[id(2)]
    modifiers: u8,
}

impl KeyboardMatrix {
    fn scan(self, code: u8) -> (bool, bool) {
        const KR2_COLUMN: u16 = 1 << 8;
        let mut rows = 1 << ((code >> 3) & 7);
        let mut columns = 0;

        // Follow both directions to a fixed point. A column discovered
        // later in the pass can reach a row already visited.
        let keys = self.keys.to_le_bytes();
        loop {
            let previous_rows = rows;
            let previous_columns = columns;
            for (row, keys) in keys.into_iter().enumerate() {
                let row_bit = 1 << row;
                let switches = u16::from(keys)
                    | if self.modifiers & row_bit != 0 {
                        KR2_COLUMN
                    } else {
                        0
                    };
                if rows & row_bit != 0 {
                    columns |= switches;
                }
                if columns & switches != 0 {
                    rows |= row_bit;
                }
            }
            if rows == previous_rows && columns == previous_columns {
                return (columns & (1 << (code & 7)) != 0, columns & KR2_COLUMN != 0);
            }
        }
    }
}

/// The keyboard peripheral fitted to the motherboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardConnector {
    Detachable(KeyboardPanel),
}

impl Default for KeyboardConnector {
    fn default() -> Self {
        Self::new(false)
    }
}

/// The detachable XEGS panel and its electrical connection.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct KeyboardPanel {
    #[id(1)]
    matrix: KeyboardMatrix,
    #[id(2)]
    connected: bool,
}

impl KeyboardConnector {
    /// A panel with all its switches open.
    #[must_use]
    pub const fn new(connected: bool) -> Self {
        Self::Detachable(KeyboardPanel {
            matrix: KeyboardMatrix {
                keys: 0,
                modifiers: 0,
            },
            connected,
        })
    }

    /// Whether the panel is electrically connected.
    #[must_use]
    pub const fn connected(self) -> bool {
        let Self::Detachable(panel) = self;
        panel.connected
    }

    /// Change presence and discard any host-held switches on disconnect.
    pub fn set_connected(&mut self, present: bool) {
        let Self::Detachable(panel) = self;
        if present {
            panel.connected = true;
        } else {
            *self = Self::new(false);
        }
    }

    /// Closed switches before scanning, without any phantom contacts.
    /// The matrix uses scan codes and the extra column uses row numbers.
    #[must_use]
    pub const fn contacts(self) -> (u64, u8) {
        let Self::Detachable(panel) = self;
        (panel.matrix.keys, panel.matrix.modifiers)
    }

    /// Set a matrix contact on a connected panel.
    pub fn set_key(&mut self, key: Key, pressed: bool) {
        let Self::Detachable(panel) = self;
        if panel.connected {
            let mask = 1 << (key as u8);
            panel.matrix.keys = (panel.matrix.keys & !mask) | (u64::from(pressed) * mask);
        }
    }

    /// Set a shared KR2 contact on a connected panel.
    pub fn set_modifier(&mut self, modifier: Modifier, pressed: bool) {
        let Self::Detachable(panel) = self;
        if panel.connected {
            let mask = 1 << (modifier as u8);
            panel.matrix.modifiers = (panel.matrix.modifiers & !mask) | (u8::from(pressed) * mask);
        }
    }

    /// Return asserted (KR1, KR2) for the six-bit POKEY scan code.
    #[must_use]
    pub fn scan(self, code: u8) -> (bool, bool) {
        let Self::Detachable(panel) = self;
        if panel.connected {
            panel.matrix.scan(code)
        } else {
            (false, false)
        }
    }
}

impl KeyboardPanel {
    /// Check that all closed contacts exist and belong to a connected panel.
    #[must_use]
    pub const fn valid(self) -> bool {
        const MODIFIERS: u8 = (1 << Modifier::Control as u8)
            | (1 << Modifier::Shift as u8)
            | (1 << Modifier::Break as u8);
        self.matrix.keys & !Key::FITTED == 0
            && self.matrix.modifiers & !MODIFIERS == 0
            && (self.connected || (self.matrix.keys == 0 && self.matrix.modifiers == 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_switches_form_a_phantom_help_contact() {
        let mut keyboard = KeyboardConnector::new(true);
        for key in [Key::L, Key::J, Key::V, Key::A] {
            keyboard.set_key(key, true);
            assert!(keyboard.scan(key as u8).0);
        }
        assert_eq!(keyboard.scan(Key::Help as u8), (true, false));
        assert_eq!(keyboard.scan(Key::H as u8), (false, false));

        keyboard.set_key(Key::L, false);
        assert_eq!(keyboard.scan(Key::Help as u8), (false, false));
    }

    #[test]
    fn kr2_has_three_sampled_contacts_and_can_carry_a_phantom_key() {
        for (modifier, code) in [
            (Modifier::Control, 0),
            (Modifier::Shift, 0x10),
            (Modifier::Break, 0x30),
        ] {
            let mut keyboard = KeyboardConnector::new(true);
            keyboard.set_modifier(modifier, true);
            for sampled_code in [0, 0x10, 0x30] {
                assert_eq!(keyboard.scan(sampled_code), (false, code == sampled_code));
            }
        }

        let mut keyboard = KeyboardConnector::new(true);
        keyboard.set_modifier(Modifier::Control, true);
        keyboard.set_modifier(Modifier::Shift, true);
        keyboard.set_key(Key::J, true);
        assert_eq!(keyboard.scan(Key::Help as u8), (true, true));
        keyboard.set_modifier(Modifier::Shift, false);
        assert_eq!(keyboard.scan(Key::Help as u8), (false, false));

        keyboard.set_key(Key::L, true);
        keyboard.set_key(Key::V, true);
        assert_eq!(keyboard.scan(Key::V as u8), (true, true));
    }

    #[test]
    fn presence_gates_the_detachable_panel() {
        let mut keyboard = KeyboardConnector::new(false);
        keyboard.set_key(Key::Help, true);
        keyboard.set_modifier(Modifier::Shift, true);
        assert!(!keyboard.connected());
        assert_eq!(keyboard.scan(Key::Help as u8), (false, false));
        keyboard.set_connected(true);
        assert!(keyboard.connected());
        assert_eq!(keyboard.scan(Key::Help as u8), (false, false));
        keyboard.set_key(Key::Help, true);
        keyboard.set_modifier(Modifier::Shift, true);
        assert_eq!(keyboard.scan(Key::Help as u8), (true, true));
        keyboard.set_connected(false);
        keyboard.set_connected(true);
        assert_eq!(keyboard.scan(Key::Help as u8), (false, false));
    }
}
