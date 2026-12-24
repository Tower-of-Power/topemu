// SPDX-License-Identifier: MPL-2.0
//! Timer module of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `2020` | `TSR` status | 7 T0 overflow; 6, 5, 4 T1 match, capture, overflow; 3, 2, 1 the same for T2. Write 1 to clear |
//! | `2021` | `TCR` control | 7–6 T1 edge, 5–4 T1 mode, 3–2 T2 edge, 1–0 T2 mode. Edge: `00` none, `01` rising, `10` falling, `11` both. Mode: `00` off, `01` match, `10` capture, `11` event count |
//! | `2022`–`2023` | reload register | high, low |
//! | `2024`–`2025` | T0 | high, low |
//! | `2026`–`2027` | T1 | high, low |
//! | `2028`–`2029` | T2 | high, low |
//!
//! Official \[1] §12, §14.
//!
//! # Behaviour and quirks
//!
//! 1. **Tick.** The timer is clocked at the oscillator divided by 192, which
//!    is 6.4 µs with a 30 MHz oscillator.
//! 2. **T0.** Counts up. On overflow it sets the overflow flag and loads the
//!    reload register.
//! 3. **Match.** When T0 equals the timer register the match flag is set and
//!    the timer's pin goes low; every T0 overflow sets the pin high. Official
//!    \[1] Table 67. When both fall on one tick the match is applied last
//!    (inferred).
//! 4. **Capture.** A selected edge on the pin copies T0 into the timer
//!    register and sets the capture flag. Official \[1] Table 67.
//! 5. **Event count.** A selected edge adds 1 to the timer register. Going
//!    from `FFFF` to `0000` sets the overflow flag. Official \[1] Tables 67
//!    and 68. The table also says that the timer itself resets this flag in
//!    event-count mode, without saying when, while the text says that the
//!    timer never resets a flag; here only software does ([U-4611]).
//! 6. **Interrupt.** Each event that sets a flag requests the interrupt, also
//!    when the flag was still set. The level comes from `PICR1`. The flags
//!    say which event interrupted (official \[1] §12.1.2); that a flag left
//!    set does not hold back the next request is inferred from \[2].
//!
//! # Known unknowns
//!
//! - [U-4611]: self-resetting overflow flag of T1 and T2.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.13, §12 (pages 73–75), §14.
//! - \[2] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
//!   `src/devices/machine/scc68070.cpp:606-617` (T0 only).
//!
//! [U-4611]: ../../../docs/unknowns/U-4611-cdi-scc68070-timer-overflow-flag.md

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
    /// Input levels of the T1 (bit 0) and T2 (bit 1) pins.
    inputs: u8,
    /// Output levels of the same pins in match mode.
    outputs: u8,
}

pod_struct!(Timer {
    1 => status: u8,
    2 => control: u8,
    3 => reload: u16,
    4 => counters: [u16; 3],
    5 => inputs: u8,
    6 => outputs: u8,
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
        inputs: 0,
        outputs: 0,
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

    /// Level the chip drives on the pin of T1 (`timer` 1) or T2 (2), `None`
    /// when the pin is an input.
    #[must_use]
    pub const fn output(&self, timer: u8) -> Option<bool> {
        let index = Self::pin(timer);
        match self.mode(index) {
            Mode::Match => Some(self.outputs & (1 << index) != 0),
            _ => None,
        }
    }

    /// 0 for T1, 1 for T2.
    const fn pin(timer: u8) -> u8 {
        (timer != 1) as u8
    }

    const fn mode(&self, index: u8) -> Mode {
        let (first, second) = self.modes();
        if index == 0 { first } else { second }
    }

    /// Sets `flag`, given for T1, in the place of timer `index`.
    const fn flag(&mut self, index: u8, flag: u8) {
        self.status |= flag >> (3 * index);
    }

    /// One tick of T0 and its matches (quirks 2 and 3). Returns true when it
    /// requests the interrupt.
    pub const fn tick(&mut self) -> bool {
        let (next, overflow) = self.counters[0].overflowing_add(1);
        let now = if overflow { self.reload } else { next };
        self.counters[0] = now;
        if overflow {
            self.status |= TSR_T0_OVERFLOW;
            self.outputs = 3;
        }
        let mut event = overflow;
        let mut index = 0;
        while index < 2 {
            if matches!(self.mode(index), Mode::Match) && self.counters[index as usize + 1] == now {
                self.flag(index, TSR_T1_MATCH);
                self.outputs &= !(1 << index);
                event = true;
            }
            index += 1;
        }
        event
    }

    /// The pin of T1 (`timer` 1) or T2 (2) has this level now (quirks 4 and
    /// 5). Returns true when it requests the interrupt.
    pub const fn input(&mut self, timer: u8, level: bool) -> bool {
        let index = Self::pin(timer);
        let bit = 1 << index;
        if (self.inputs & bit != 0) == level {
            return false;
        }
        self.inputs ^= bit;
        let edges = if index == 0 {
            self.control >> 6
        } else {
            self.control >> 2
        };
        let selected = edges & if level { 1 } else { 2 } != 0;
        if !selected {
            return false;
        }
        let register = index as usize + 1;
        match self.mode(index) {
            Mode::Off | Mode::Match => false,
            Mode::Capture => {
                self.counters[register] = self.counters[0];
                self.flag(index, TSR_T1_CAPTURE);
                true
            }
            Mode::EventCount => {
                let (next, overflow) = self.counters[register].overflowing_add(1);
                self.counters[register] = next;
                if overflow {
                    self.flag(index, TSR_T1_OVERFLOW);
                }
                overflow
            }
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
