// SPDX-License-Identifier: MPL-2.0
//! Bandai KARNAK cartridge mapper: timer and ADPCM decoder.
//!
//! # Used in
//!
//! Benesse Pocket Challenge V2 cartridges, running on the ASWAN system chip \[1].
//!
//! # Overview
//!
//! KARNAK is believed to be a revision of the Bandai 2003 mapper chip that
//! removes the Seiko S-3511A real-time clock interface (`0xCA`-`0xCB`) and
//! replaces it with a programmable interval timer and a hardware 4-bit ADPCM
//! decoder at ports `0xD6`, `0xD8` and `0xD9` \[1]. It retains the Bandai 2003
//! extended banking ports (`0xC0`-`0xC3`, `0xCF`, `0xD0`-`0xD5`), optional
//! serial EEPROM interface (`0xC4`-`0xC8`), general-purpose output ports
//! (`0xCC`-`0xCD`), and ROM-in-save-window control (`0xCE`) \[1].
//!
//! The timer is clocked from the cartridge clock pin at 384 000 Hz (processor
//! clock divided by 8, [`crate::timing::CARTRIDGE_CLOCK_DIVIDER`]) and drives
//! the console's cartridge interrupt line (`Source::Cartridge`) \[1]\[3].
//! Software services the timer interrupt by feeding ADPCM nibbles into `0xD8`,
//! reading the decoded unsigned 8-bit sample from `0xD9`, and forwarding it to
//! the ASWAN sound chip (for example Channel 2 voice mode at port `0x89`).
//!
//! # Register / port map
//!
//! ```text
//! Port  Access  Bits        Function
//! ----  ------  ----------  --------------------------------------------------
//! 0xC0  R/W 8   00bb bbbb   Linear ROM window 1 MiB bank (mirror 0xCF)
//! 0xC1  R/W 8   bbbb bbbb   Save RAM / flash 64 KiB bank, low byte (0xD0)
//! 0xC2  R/W 8   bbbb bbbb   ROM window 0 64 KiB bank, low byte (0xD2)
//! 0xC3  R/W 8   bbbb bbbb   ROM window 1 64 KiB bank, low byte (0xD4)
//! 0xC4  R/W 16  dddd dddd   Cartridge serial EEPROM data (when fitted)
//! 0xC6  R/W 16  cccc cccc   Cartridge serial EEPROM command (when fitted)
//! 0xC8  R/W 8   acwr ..rd   Cartridge serial EEPROM control / status
//! 0xCA  --      --          Unmapped (RTC removed on KARNAK)
//! 0xCB  --      --          Unmapped (RTC removed on KARNAK)
//! 0xCC  R/W 8   0000 oooo   GPO pin direction (physical bonding unverified)
//! 0xCD  R/W 8   0000 dddd   GPO pin level (physical bonding unverified)
//! 0xCE  R/W 8   0000 000r   Self-Flash: map ROM at 0x10000 (bonding unverified)
//! 0xCF  R/W 8   00bb bbbb   Mirror of 0xC0
//! 0xD0  R/W 16  0000 00bb   10-bit save RAM / flash bank (low 0xC1, high 0xD1)
//! 0xD2  R/W 16  0000 00bb   10-bit ROM0 bank (low 0xC2, high 0xD3)
//! 0xD4  R/W 16  0000 00bb   10-bit ROM1 bank (low 0xC3, high 0xD5)
//! 0xD6  R/W 8   eppp pppp   Timer/ADPCM control: bit 7 enable, bits 6..0 period
//! 0xD8  R/W 8   aaaa bbbb   ADPCM input nibble pair (high nibble first, then low)
//! 0xD9  R   8   ssss ssss   Decoded 8-bit unsigned PCM sample (writes ignored)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Timer period.** When `0xD6` bit 7 is set, the timer asserts the
//!    cartridge interrupt every `(period + 1) * 2` cartridge clocks at 384 kHz
//!    (16 to 2048 processor clocks, i.e. 192 kHz down to 1500 Hz) \[1]\[2]\[3].
//!    `consensus`.
//! 2. **Enable and reset (`0xD6`).** Reading `0xD6` returns the last byte
//!    written \[1]\[2]\[3]. Clearing bit 7 disables both the timer and the
//!    ADPCM decoder, deasserts the timer interrupt, clears the timer counter,
//!    and resets the ADPCM decoder to accumulator `0x100` (output `0x80`), step
//!    index `0`, and high-nibble-first phase \[1]\[2]\[3]. Writing `0xD6` with
//!    bit 7 still set updates the period without resetting the ADPCM decoder
//!    \[2]\[3]. `consensus`.
//! 3. **ADPCM nibble order (`0xD8`).** Each write while enabled decodes one
//!    4-bit nibble: the first write after reset/enable uses bits `7..=4`, the
//!    second uses bits `3..=0`, and subsequent writes alternate. Writes while
//!    disabled do not advance the decoder \[1]\[2]\[3]. `consensus`.
//! 4. **Port `0xD8` readback and `0xD9` writes.** Hardware testing reports that
//!    reading `0xD8` returns the last written byte regardless of enable state,
//!    and writing `0xD9` has no effect \[2] (`single-source (KarnakTest)`; ares
//!    returns `0xFF` on `0xD8`, see U-4387).
//! 5. **ADPCM step algorithm and saturation (`0xD9`).** The decoder uses the
//!    NEC uPD775x 16-level step magnitude and index adjustment tables \[2]\[3]\[4].
//!    The internal accumulator is 10 bits wide and wraps modulo `0x400` without
//!    clamping; reading `0xD9` does not mutate state and applies hardware
//!    output saturation \[1]\[2]\[3]:
//!    - `0x000..=0x1FF` -> `(accumulator >> 1)` (bits `8..=1`)
//!    - `0x200..=0x2FF` -> `0xFF`
//!    - `0x300..=0x3FF` -> `0x00`
//!    `consensus`.
//! 6. **Conversion latency.** Hardware testing observes up to 2 cartridge
//!    clocks (16 processor clocks) between a write to `0xD8` and the updated
//!    sample appearing on `0xD9`, down to 0 clocks depending on phase \[2].
//!    This model decodes immediately on write to `0xD8`, matching ares \[3]
//!    (U-4387).
//! 7. **GPO and Self-Flash pins.** Ports `0xCC`-`0xCE` are present in the
//!    programming interface like Bandai 2003, but whether their pins are
//!    physically exposed on KARNAK silicon is unverified \[1]\[2] (U-4387).
//!
//! # Known unknowns
//!
//! - U-4387: KARNAK ADPCM conversion latency phase, `0xD7`/`0xD8` readback,
//!   exact timer interrupt pulse width and period-change reload, and whether
//!   GPO (`0xCC`-`0xCD`) and Self-Flash (`0xCE`) pins are bonded on silicon.
//!
//! # References
//!
//! 1. `WSdev` wiki, "KARNAK", <https://ws.nesdev.org/wiki/KARNAK>
//! 2. Fredrik Ahlström, `KarnakTest` v0.1.0 (`800f7281`), `README.md` and
//!    `KarnakTest.asm:1006-1092,1752-1770`,
//!    <https://github.com/FluBBaOfWard/KarnakTest>
//! 3. `ref: ares@99a40a48:ares/ws/cartridge/karnak.cpp:1-62` and
//!    `ares/ws/cartridge/io.cpp:79-94,178-188`
//! 4. NEC, *uPD775x ADPCM speech synthesizer family* (step-magnitude and
//!    step-index tables, verified against hardware in \[2])

use top_state::Pod;

/// Power-on and reset value of the 10-bit ADPCM accumulator (outputs `0x80`).
pub const INITIAL_ACCUMULATOR: u16 = 0x100;
/// Bit mask of the 10-bit wrapping ADPCM accumulator.
pub const ACCUMULATOR_MASK: u16 = 0x03FF;
/// Highest valid step index in the 16-row NEC uPD775x table.
pub const MAX_STEP_INDEX: u8 = 15;
/// Maximum timer countdown in cartridge clocks: `(0x7F + 1) * 2`.
pub const MAX_TIMER_COUNTER: u16 = 256;

/// NEC uPD775x 16x8 unsigned ADPCM step magnitudes \[2]\[3]\[4].
///
/// Indexed as `[step_index][nibble & 0x07]`. Bit 3 of the 4-bit nibble
/// selects subtraction when set and addition when clear.
pub const UPD775X_MAGNITUDE: [[u16; 8]; 16] = [
    [0, 0, 1, 2, 3, 5, 7, 10],
    [0, 1, 2, 3, 4, 6, 8, 13],
    [0, 1, 2, 4, 5, 7, 10, 15],
    [0, 1, 3, 4, 6, 9, 13, 19],
    [0, 2, 3, 5, 8, 11, 15, 23],
    [0, 2, 4, 7, 10, 14, 19, 29],
    [0, 3, 5, 8, 12, 16, 22, 33],
    [1, 4, 7, 10, 15, 20, 29, 43],
    [1, 4, 8, 13, 18, 25, 35, 53],
    [1, 6, 10, 16, 22, 31, 43, 64],
    [2, 7, 12, 19, 27, 37, 51, 76],
    [2, 9, 16, 24, 34, 46, 64, 96],
    [3, 11, 19, 29, 41, 57, 79, 117],
    [4, 13, 24, 36, 50, 69, 96, 143],
    [4, 16, 29, 44, 62, 85, 118, 175],
    [6, 20, 36, 54, 76, 104, 144, 214],
];

/// NEC uPD775x step-index delta for magnitude bits `nibble & 0x07` \[2]\[3]\[4].
pub const UPD775X_INDEX_DELTA: [i8; 8] = [-1, -1, 0, 0, 1, 2, 2, 3];

/// KARNAK timer and ADPCM state (ports `0xD6`, `0xD8`, `0xD9`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Karnak {
    /// Port `0xD6` bit 7: timer and ADPCM decoder enable.
    #[id(1)]
    enable: bool,
    /// Port `0xD6` bits `6..=0`: timer period (`0..=127`).
    #[id(2)]
    period: u8,
    /// Cartridge-clock (384 kHz) countdown to the next timer interrupt pulse.
    /// Zero when disabled or while the 1-cartridge-clock interrupt pulse is active.
    #[id(3)]
    timer_counter: u16,
    /// 10-bit wrapping ADPCM accumulator (`0x000..=0x3FF`).
    #[id(4)]
    accumulator: u16,
    /// Current step index (`0..=15`) into [`UPD775X_MAGNITUDE`].
    #[id(5)]
    step_index: u8,
    /// Next nibble to decode on write to `0xD8`: `false` = high, `true` = low.
    #[id(6)]
    low_nibble: bool,
    /// Last byte written to port `0xD8` (readable back per \[2]).
    #[id(7)]
    input_latch: u8,
}

impl Default for Karnak {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Karnak {
    /// Power-on state: timer and ADPCM disabled, accumulator at `0x100`
    /// (output `0x80`), step index 0, high nibble next.
    pub const POWER_ON: Self = Self {
        enable: false,
        period: 0,
        timer_counter: 0,
        accumulator: INITIAL_ACCUMULATOR,
        step_index: 0,
        low_nibble: false,
        input_latch: 0,
    };

    /// Whether all fields hold a reachable hardware state.
    #[must_use]
    pub const fn valid(&self) -> bool {
        if self.period >= 0x80
            || self.accumulator > ACCUMULATOR_MASK
            || self.step_index > MAX_STEP_INDEX
        {
            return false;
        }
        if self.enable {
            self.timer_counter <= MAX_TIMER_COUNTER
        } else {
            self.timer_counter == 0
                && self.accumulator == INITIAL_ACCUMULATOR
                && self.step_index == 0
                && !self.low_nibble
        }
    }

    /// Period in cartridge clocks (384 kHz): `(period + 1) * 2`.
    #[must_use]
    pub const fn period_clocks(&self) -> u16 {
        (self.period as u16 + 1) * 2
    }

    /// Whether the timer and ADPCM decoder are enabled (`0xD6` bit 7).
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enable
    }

    /// Raw 7-bit timer period (`0xD6` bits `6..=0`).
    #[must_use]
    pub const fn period(&self) -> u8 {
        self.period
    }

    /// Current cartridge-clock countdown (`0..=256`).
    #[must_use]
    pub const fn timer_counter(&self) -> u16 {
        self.timer_counter
    }

    /// Internal 10-bit ADPCM accumulator (`0x000..=0x3FF`).
    #[must_use]
    pub const fn accumulator(&self) -> u16 {
        self.accumulator
    }

    /// Current NEC uPD775x step index (`0..=15`).
    #[must_use]
    pub const fn step_index(&self) -> u8 {
        self.step_index
    }

    /// Whether the next write to `0xD8` decodes the low nibble (`true`) or high
    /// nibble (`false`).
    #[must_use]
    pub const fn low_nibble(&self) -> bool {
        self.low_nibble
    }

    /// Read of port `0xD6` (timer/ADPCM control).
    #[must_use]
    pub const fn control(&self) -> u8 {
        ((self.enable as u8) << 7) | (self.period & 0x7F)
    }

    /// Write to port `0xD6` (timer/ADPCM control).
    ///
    /// Clearing bit 7 disables the timer and resets the ADPCM engine and timer
    /// countdown. Setting bit 7 enables the engine; rewriting while already
    /// enabled updates the period without resetting ADPCM state \[1]\[2]\[3].
    pub fn write_control(&mut self, value: u8) {
        let was_enabled = self.enable;
        self.enable = value & 0x80 != 0;
        self.period = value & 0x7F;
        if !self.enable {
            self.timer_counter = 0;
            self.accumulator = INITIAL_ACCUMULATOR;
            self.step_index = 0;
            self.low_nibble = false;
        } else if !was_enabled {
            self.timer_counter = self.period_clocks();
        }
    }

    /// Read of port `0xD8`: returns the last written byte regardless of enable
    /// state \[2].
    #[must_use]
    pub const fn input_latch(&self) -> u8 {
        self.input_latch
    }

    /// Write to port `0xD8`: latches the byte and, when enabled, decodes one
    /// alternating nibble (high first, then low) \[1]\[2]\[3].
    pub fn write_input(&mut self, value: u8) {
        self.input_latch = value;
        if !self.enable {
            return;
        }
        let nibble = if self.low_nibble {
            value & 0x0F
        } else {
            value >> 4
        };
        self.low_nibble = !self.low_nibble;
        self.decode_nibble(nibble);
    }

    /// Read of port `0xD9`: hardware-saturated 8-bit unsigned PCM output from
    /// the 10-bit wrapping accumulator \[1]\[2]\[3].
    #[must_use]
    pub const fn sample_output(&self) -> u8 {
        if self.accumulator >= 0x300 {
            0x00
        } else if self.accumulator >= 0x200 {
            0xFF
        } else {
            (self.accumulator >> 1) as u8
        }
    }

    /// Instantaneous level of the KARNAK timer interrupt line.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.enable && self.timer_counter == 0
    }

    /// Advances the timer by `ticks` cartridge clocks (384 kHz).
    ///
    /// Returns `true` if the timer expired (reached count zero) at least once
    /// during `ticks`. Callers stepping across multiple cartridge clocks use
    /// this return value so short 1-cartridge-clock interrupt pulses are never
    /// missed on multi-cycle instructions.
    pub fn advance_cart_clocks(&mut self, ticks: u64) -> bool {
        if !self.enable || ticks == 0 {
            return false;
        }
        let reload = u64::from(self.period_clocks());
        let to_zero = if self.timer_counter == 0 {
            reload
        } else {
            u64::from(self.timer_counter)
        };
        if ticks < to_zero {
            self.timer_counter = (to_zero - ticks) as u16;
            return false;
        }
        let rem = (ticks - to_zero) % reload;
        self.timer_counter = if rem == 0 { 0 } else { (reload - rem) as u16 };
        true
    }

    fn decode_nibble(&mut self, nibble: u8) {
        let magnitude = usize::from(nibble & 0x07);
        let delta = UPD775X_MAGNITUDE[usize::from(self.step_index)][magnitude];
        let next = if nibble & 0x08 != 0 {
            self.accumulator.wrapping_sub(delta)
        } else {
            self.accumulator.wrapping_add(delta)
        };
        self.accumulator = next & ACCUMULATOR_MASK;
        let index =
            (self.step_index as i8 + UPD775X_INDEX_DELTA[magnitude]).clamp(0, MAX_STEP_INDEX as i8);
        self.step_index = index as u8;
    }
}
