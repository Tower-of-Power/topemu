// SPDX-License-Identifier: MPL-2.0
//! Variants, configuration, register bit definitions, and `Pod` savestate
//! layout (`P16C` v1) for `PIC16C5x`.

use core::fmt;
use top_state::{pod_enum, pod_struct};

/// Maximum program memory size across supported variants (`PIC16C57`).
pub const MAX_ROM_WORDS: usize = 2048;

/// General-purpose data RAM array size (`8` shared + `4 × 16` banked on `PIC16C57`).
pub const RAM_BYTES: usize = 72;

/// Trailing programmer/configuration byte count in Midway `.u64` dumps (`U-6485`).
pub const MIDWAY_U64_TRAILER_BYTES: usize = 9;

/// Nominal 18 ms watchdog period in instruction cycles at 4 MHz (1 MIPS).
pub const DEFAULT_WDT_PERIOD_CYCLES: u32 = 18_000;

/// `STATUS` bit 0: Carry / `!Borrow`.
pub const STATUS_C: u8 = 0x01;
/// `STATUS` bit 1: Digit Carry / `!Digit Borrow`.
pub const STATUS_DC: u8 = 0x02;
/// `STATUS` bit 2: Zero flag.
pub const STATUS_Z: u8 = 0x04;
/// `STATUS` bit 3: Power-down flag (read-only to software writes; `0` after `SLEEP`).
pub const STATUS_PD: u8 = 0x08;
/// `STATUS` bit 4: Time-out flag (read-only to software writes; `0` after WDT timeout).
pub const STATUS_TO: u8 = 0x10;
/// `STATUS` bit 5: Program memory page select bit 0 (`PA0`).
pub const STATUS_PA0: u8 = 0x20;
/// `STATUS` bit 6: Program memory page select bit 1 (`PA1`).
pub const STATUS_PA1: u8 = 0x40;
/// `STATUS` bit 7: General-purpose / `PA2` bit.
pub const STATUS_PA2: u8 = 0x80;
/// `STATUS` bits modifiable by software register writes (excludes `/TO` and `/PD`).
pub const STATUS_WRITABLE_MASK: u8 = 0xE7;

/// `OPTION` bits `2:0`: prescaler rate select (`PS2:PS0`).
pub const OPTION_PS_MASK: u8 = 0x07;
/// `OPTION` bit 3: prescaler assignment (`0` = `TMR0`, `1` = `WDT`).
pub const OPTION_PSA: u8 = 0x08;
/// `OPTION` bit 4: `TMR0` external clock edge (`0` = rising, `1` = falling).
pub const OPTION_T0SE: u8 = 0x10;
/// `OPTION` bit 5: `TMR0` clock source (`0` = internal, `1` = `T0CKI` pin).
pub const OPTION_T0CS: u8 = 0x20;
/// Implemented bits of `OPTION` (`5:0`).
pub const OPTION_MASK: u8 = 0x3F;

/// Supported Microchip `PIC16C5x` baseline 12-bit variants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    /// `PIC16C54`: 512 × 12-bit ROM, 25 B RAM (1 bank), `PORTA` + `PORTB`.
    Pic16c54 = 0,
    /// `PIC16C55`: 512 × 12-bit ROM, 24 B RAM (1 bank), `PORTA` + `PORTB` + `PORTC`.
    Pic16c55 = 1,
    /// `PIC16C56`: 1,024 × 12-bit ROM, 25 B RAM (1 bank), `PORTA` + `PORTB`.
    Pic16c56 = 2,
    /// `PIC16C57`: 2,048 × 12-bit ROM, 72 B RAM (4 banks), `PORTA` + `PORTB` + `PORTC`.
    Pic16c57 = 3,
}

pod_enum!(Variant: u8 {
    Pic16c54 = 0,
    Pic16c55 = 1,
    Pic16c56 = 2,
    Pic16c57 = 3,
});

impl Variant {
    /// Program memory capacity in 12-bit instruction words.
    #[must_use]
    pub const fn rom_words(self) -> usize {
        match self {
            Self::Pic16c54 | Self::Pic16c55 => 512,
            Self::Pic16c56 => 1024,
            Self::Pic16c57 => 2048,
        }
    }

    /// Program counter bitmask (9-, 10-, or 11-bit).
    #[must_use]
    pub const fn pc_mask(self) -> u16 {
        match self {
            Self::Pic16c54 | Self::Pic16c55 => 0x01FF,
            Self::Pic16c56 => 0x03FF,
            Self::Pic16c57 => 0x07FF,
        }
    }

    /// Reset vector address at the top of program memory.
    #[must_use]
    pub const fn reset_vector(self) -> u16 {
        self.pc_mask()
    }

    /// Whether file register `0x07` is `PORTC` (`true`) or general-purpose RAM (`false`).
    #[must_use]
    pub const fn has_port_c(self) -> bool {
        matches!(self, Self::Pic16c55 | Self::Pic16c57)
    }

    /// Whether data memory `0x10..=0x1F` is banked across 4 banks via `FSR[6:5]`.
    #[must_use]
    pub const fn has_banks(self) -> bool {
        matches!(self, Self::Pic16c57)
    }

    /// Unimplemented upper `FSR` bits that always read back as `1`.
    #[must_use]
    pub const fn fsr_ones_mask(self) -> u8 {
        match self {
            Self::Pic16c54 | Self::Pic16c55 | Self::Pic16c56 => 0xE0,
            Self::Pic16c57 => 0x80,
        }
    }
}

/// Immutable hardware fuse configuration for a [`crate::Pic16c5x`] instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    /// Silicon variant (`PIC16C54`/`55`/`56`/`57`).
    pub variant: Variant,
    /// Configuration fuse `WDTE`: enables the watchdog timer when `true`.
    pub wdt_enabled: bool,
    /// Base WDT timeout period in instruction cycles before prescaling (must be `>= 1`).
    pub wdt_period_cycles: u32,
}

impl Config {
    /// Default configuration for `variant` with WDT disabled.
    #[must_use]
    pub const fn new(variant: Variant) -> Self {
        Self {
            variant,
            wdt_enabled: false,
            wdt_period_cycles: DEFAULT_WDT_PERIOD_CYCLES,
        }
    }

    /// Return a copy with the `WDTE` fuse set to `enabled`.
    #[must_use]
    pub const fn with_wdt(mut self, enabled: bool) -> Self {
        self.wdt_enabled = enabled;
        self
    }

    /// Return a copy with a custom base WDT timeout period (clamped to at least 1 cycle).
    #[must_use]
    pub const fn with_wdt_period(mut self, cycles: u32) -> Self {
        self.wdt_period_cycles = if cycles == 0 { 1 } else { cycles };
        self
    }

    /// Effective base WDT period in instruction cycles (at least `1`).
    #[must_use]
    pub const fn effective_wdt_period(self) -> u32 {
        if self.wdt_period_cycles == 0 {
            1
        } else {
            self.wdt_period_cycles
        }
    }
}

/// Errors returned when loading program ROM into [`crate::Pic16c5x`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RomLoadError {
    /// Word slice exceeds the variant's program memory capacity.
    TooManyWords {
        /// Variant ROM capacity in 12-bit words.
        capacity: usize,
        /// Provided slice length in words.
        actual: usize,
    },
    /// Byte image does not match either raw LE words (`2 * words`) or
    /// Midway `.u64` length (`2 * words + 9`).
    InvalidByteLength {
        /// Expected raw little-endian byte length (`2 * rom_words`).
        expected_raw: usize,
        /// Expected Midway `.u64` byte length (`2 * rom_words + 9`).
        expected_with_trailer: usize,
        /// Provided byte slice length.
        actual: usize,
    },
}

impl fmt::Display for RomLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooManyWords { capacity, actual } => {
                write!(
                    f,
                    "PIC16C5x ROM has {actual} words, exceeding capacity {capacity}"
                )
            }
            Self::InvalidByteLength {
                expected_raw,
                expected_with_trailer,
                actual,
            } => {
                write!(
                    f,
                    "PIC16C5x ROM byte length {actual} does not match {expected_raw} or {expected_with_trailer}"
                )
            }
        }
    }
}

/// Complete architectural and internal state of a `PIC16C5x` (`P16C` v1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    /// Silicon variant.
    pub variant: Variant,
    /// 8-bit working accumulator (`W`).
    pub w: u8,
    /// Program counter (`0..=variant.pc_mask()`).
    pub pc: u16,
    /// 2-level hardware call stack (`stack[0]` = Level 1 top, `stack[1]` = Level 2).
    pub stack: [u16; 2],
    /// `STATUS` register (`PA2:PA0`, `/TO`, `/PD`, `Z`, `DC`, `C`).
    pub status: u8,
    /// `FSR` indirect pointer and bank select (unimplemented upper bits stored as `1`).
    pub fsr: u8,
    /// `TMR0` / `RTCC` 8-bit timer/counter.
    pub tmr0: u8,
    /// `OPTION` register (`bits 5:0`).
    pub option: u8,
    /// 8-bit prescaler counter shared between `TMR0` and `WDT`.
    pub prescaler: u8,
    /// Remaining `TMR0` write-inhibit instruction cycles (`0..=2`).
    pub tmr0_inhibit: u8,
    /// Previous sampled level of the external `T0CKI` pin.
    pub t0cki_prev: bool,
    /// Watchdog base instruction-cycle sub-counter.
    pub wdt_counter: u32,
    /// `true` while halted in `SLEEP` mode.
    pub sleeping: bool,
    /// `true` while active-low `/MCLR` reset pin is held low.
    pub mclr_held: bool,
    /// Direction latches `[TRISA, TRISB, TRISC]` (`1` = input, `0` = output).
    pub tris: [u8; 3],
    /// Output latches `[PORTA, PORTB, PORTC]`.
    pub port_latch: [u8; 3],
    /// File register `0x07` general-purpose RAM on `PIC16C54`/`56` (`0` on `55`/`57`).
    pub gp07: u8,
    /// Data RAM: `[0..8]` = shared `0x08..=0x0F`, `[8..72]` = 4 banks × 16 B (`0x10..=0x1F`).
    pub ram: [u8; RAM_BYTES],
}

pod_struct!(State {
    1 => variant: Variant,
    2 => w: u8,
    3 => pc: u16 => 0..2048,
    4 => stack: [u16; 2],
    5 => status: u8,
    6 => fsr: u8,
    7 => tmr0: u8,
    8 => option: u8 => 0..64,
    9 => prescaler: u8,
    10 => tmr0_inhibit: u8 => 0..3,
    11 => t0cki_prev: bool,
    12 => wdt_counter: u32,
    13 => sleeping: bool,
    14 => mclr_held: bool,
    15 => tris: [u8; 3],
    16 => port_latch: [u8; 3],
    17 => gp07: u8,
    18 => ram: [u8; 72],
});

impl State {
    /// Deterministic power-on reset state for `variant`.
    #[must_use]
    pub const fn power_on(variant: Variant) -> Self {
        Self {
            variant,
            w: 0,
            pc: variant.reset_vector(),
            stack: [0, 0],
            status: STATUS_TO | STATUS_PD,
            fsr: variant.fsr_ones_mask(),
            tmr0: 0,
            option: OPTION_MASK,
            prescaler: 0,
            tmr0_inhibit: 0,
            t0cki_prev: false,
            wdt_counter: 0,
            sleeping: false,
            mclr_held: false,
            tris: [0x0F, 0xFF, 0xFF],
            port_latch: [0, 0, 0],
            gp07: 0,
            ram: [0; RAM_BYTES],
        }
    }
}
