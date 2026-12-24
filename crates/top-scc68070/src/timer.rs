// SPDX-License-Identifier: MPL-2.0
//! Timer module of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `2020` | `TSR` status | 7 T0 overflow; 6, 5, 4 T1 match, capture, overflow; 3, 2, 1 the same for T2. Write 1 to clear |
//! | `2021` | `TCR` control | 7–6 T1 edge, 5–4 T1 mode, 3–2 T2 edge, 1–0 T2 mode |
//! | `2022`–`2023` | reload register | high, low |
//! | `2024`–`2025` | T0 | high, low |
//! | `2026`–`2027` | T1 | high, low |
//! | `2028`–`2029` | T2 | high, low |
//!
//! Official \[1] §14 and the timer section.
//!
//! # Behaviour and quirks
//!
//! 1. **Tick.** The timer is clocked at the oscillator divided by 192, which
//!    is 6.4 µs with a 30 MHz oscillator.
//! 2. **T0.** Counts up. On overflow it sets the overflow flag and loads the
//!    reload register.
//! 3. **T1 and T2 modes.** Mode codes are off, match, capture and event
//!    count, with an edge selection for the external pin. Their exact
//!    behaviour is transcribed with the timer ticket; this module stores the
//!    registers and steps T0 only.
//! 4. **Interrupt.** The timer requests its interrupt while a status flag is
//!    set; the level comes from `PICR1`. That every flag requests it is
//!    inferred from the single timer level field.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.13, §14.

use top_state::pod_struct;

/// `TSR` bits.
pub const TSR_T0_OVERFLOW: u8 = 0x80;
pub const TSR_T1_MATCH: u8 = 0x40;
pub const TSR_T1_CAPTURE: u8 = 0x20;
pub const TSR_T1_OVERFLOW: u8 = 0x10;
pub const TSR_T2_MATCH: u8 = 0x08;
pub const TSR_T2_CAPTURE: u8 = 0x04;
pub const TSR_T2_OVERFLOW: u8 = 0x02;
pub const TSR_MASK: u8 = 0xfe;

/// `TCR` fields.
pub const TCR_T1_EDGE: u8 = 0xc0;
pub const TCR_T1_MODE: u8 = 0x30;
pub const TCR_T2_EDGE: u8 = 0x0c;
pub const TCR_T2_MODE: u8 = 0x03;

/// Mode codes of T1 and T2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Off,
    Match,
    Capture,
    EventCount,
}

impl Mode {
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code & 3 {
            0 => Self::Off,
            1 => Self::Match,
            2 => Self::Capture,
            _ => Self::EventCount,
        }
    }
}

/// Timer registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    status: u8,
    control: u8,
    reload: u16,
    /// T0, T1, T2.
    counters: [u16; 3],
}

pod_struct!(Timer {
    1 => status: u8,
    2 => control: u8,
    3 => reload: u16,
    4 => counters: [u16; 3],
});

impl Default for Timer {
    fn default() -> Self {
        Self::RESET
    }
}

impl Timer {
    /// Counters at zero, both extra timers off, no flag set.
    pub const RESET: Self = Self {
        status: 0,
        control: 0,
        reload: 0,
        counters: [0; 3],
    };

    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    #[must_use]
    pub const fn reload(&self) -> u16 {
        self.reload
    }

    /// Counter `timer` (0–2).
    #[must_use]
    pub const fn counter(&self, timer: u8) -> u16 {
        self.counters[(timer % 3) as usize]
    }

    /// Mode of T1 and of T2.
    #[must_use]
    pub const fn modes(&self) -> (Mode, Mode) {
        (
            Mode::from_code(self.control >> 4),
            Mode::from_code(self.control),
        )
    }

    /// Write to `TSR`: each 1 clears its flag.
    pub const fn write_status(&mut self, value: u8) {
        self.status &= !(value & TSR_MASK);
    }

    pub const fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    /// Writes one byte of the reload register.
    pub const fn write_reload(&mut self, low: bool, value: u8) {
        self.reload = replace_byte(self.reload, low, value);
    }

    /// Writes one byte of counter `timer` (0–2).
    pub const fn write_counter(&mut self, timer: u8, low: bool, value: u8) {
        let index = (timer % 3) as usize;
        self.counters[index] = replace_byte(self.counters[index], low, value);
    }

    /// True while the timer asks for its interrupt (quirk 4).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.status != 0
    }

    /// One timer tick for T0 (quirk 2). T1 and T2 are not stepped yet
    /// (quirk 3).
    pub const fn tick(&mut self) {
        let (next, overflow) = self.counters[0].overflowing_add(1);
        if overflow {
            self.counters[0] = self.reload;
            self.status |= TSR_T0_OVERFLOW;
        } else {
            self.counters[0] = next;
        }
    }
}

const fn replace_byte(word: u16, low: bool, value: u8) -> u16 {
    if low {
        (word & 0xff00) | value as u16
    } else {
        (word & 0x00ff) | ((value as u16) << 8)
    }
}
