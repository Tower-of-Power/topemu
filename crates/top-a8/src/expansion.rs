// SPDX-License-Identifier: MPL-2.0
//! PORTB-banked RAM in the `$4000–7FFF` window: the stock 130XE and the
//! 320, 576 and 1088 KiB upgrades.
//!
//! ## Decode
//!
//! Selector bits are listed from the least significant bit of the bank
//! number, and a low pin contributes a 1. An enable pin is active low.
//! Joint profiles give both bus masters bit 4. Split profiles give the CPU
//! bit 4 and ANTIC bit 5, with one bank number for both.
//!
//! | Profile | Total KiB | Selectors | CPU | ANTIC | Suppressed while either master is extended |
//! |---|---|---|---|---|---|
//! | 130XE | 128 | 2, 3 | 4 | 5 | none |
//! | 320 RAMBO | 320 | 2, 3, 5, 6 | 4 | 4 | none |
//! | 320 COMPY | 320 | 2, 3, 6, 7 | 4 | 5 | self-test |
//! | 576 RAMBO | 576 | 2, 3, 5, 6, 1 | 4 | 4 | BASIC |
//! | 576 COMPY | 576 | 2, 3, 6, 7, 1 | 4 | 5 | BASIC, self-test |
//! | 1088 RAMBO | 1088 | 2, 3, 5, 6, 1, 7 | 4 | 4 | BASIC, self-test |
//!
//! ## Quirks
//!
//! 1. Suppression is global: a master still on main RAM also loses the
//!    overlay. It ends when both masters are back on main RAM.
//! 2. A self-test that is not suppressed covers the selected bank at
//!    `$5000–57FF` for both masters.
//! 3. The XEGS game follows b6 whenever BASIC is off, including when b6
//!    also selects a bank and when an expansion suppressed BASIC (U-3305).
//!
//! An upgrade fits the boards with the MMU and 64 KiB of base RAM: 800XL,
//! 65XE, 800XE, 130XE (replacing its own 64 KiB of banks) and XEGS
//! (U-3304). It changes neither firmware nor controller wiring.
//!
//! See `crates/top-machine-a8/src/lib.rs`, "Extended RAM decode", and ADR-0039 §2.

/// A RAM upgrade fitted in place of the model's stock population.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Expansion {
    Rambo320,
    Compy320,
    Rambo576,
    Compy576,
    Rambo1088,
}

impl Expansion {
    pub const ALL: [Self; 5] = [
        Self::Rambo320,
        Self::Compy320,
        Self::Rambo576,
        Self::Compy576,
        Self::Rambo1088,
    ];

    /// Base plus extended DRAM.
    #[must_use]
    pub const fn ram_kib(self) -> u16 {
        match self {
            Self::Rambo320 | Self::Compy320 => 320,
            Self::Rambo576 | Self::Compy576 => 576,
            Self::Rambo1088 => 1088,
        }
    }

    pub(crate) const fn scheme(self) -> &'static BankScheme {
        match self {
            Self::Rambo320 => &RAMBO_320,
            Self::Compy320 => &COMPY_320,
            Self::Rambo576 => &RAMBO_576,
            Self::Compy576 => &COMPY_576,
            Self::Rambo1088 => &RAMBO_1088,
        }
    }
}

const CPU_ENABLE: u8 = 0x10;
const ANTIC_ENABLE: u8 = 0x20;

/// The decode table of one banked window.
pub(crate) struct BankScheme {
    /// PORTB bit numbers, least significant bank bit first.
    selectors: &'static [u8],
    cpu: u8,
    antic: u8,
    suppresses_basic: bool,
    suppresses_self_test: bool,
}

pub(crate) const STOCK_130XE: BankScheme = BankScheme {
    selectors: &[2, 3],
    cpu: CPU_ENABLE,
    antic: ANTIC_ENABLE,
    suppresses_basic: false,
    suppresses_self_test: false,
};
const RAMBO_320: BankScheme = BankScheme {
    selectors: &[2, 3, 5, 6],
    cpu: CPU_ENABLE,
    antic: CPU_ENABLE,
    suppresses_basic: false,
    suppresses_self_test: false,
};
const COMPY_320: BankScheme = BankScheme {
    selectors: &[2, 3, 6, 7],
    cpu: CPU_ENABLE,
    antic: ANTIC_ENABLE,
    suppresses_basic: false,
    suppresses_self_test: true,
};
const RAMBO_576: BankScheme = BankScheme {
    selectors: &[2, 3, 5, 6, 1],
    cpu: CPU_ENABLE,
    antic: CPU_ENABLE,
    suppresses_basic: true,
    suppresses_self_test: false,
};
const COMPY_576: BankScheme = BankScheme {
    selectors: &[2, 3, 6, 7, 1],
    cpu: CPU_ENABLE,
    antic: ANTIC_ENABLE,
    suppresses_basic: true,
    suppresses_self_test: true,
};
const RAMBO_1088: BankScheme = BankScheme {
    selectors: &[2, 3, 5, 6, 1, 7],
    cpu: CPU_ENABLE,
    antic: CPU_ENABLE,
    suppresses_basic: true,
    suppresses_self_test: true,
};

/// What one PORTB value selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Window {
    pub bank: u8,
    pub cpu: bool,
    pub antic: bool,
    pub suppressed: Suppressed,
}

/// ROM overlays the extended window turns off for both masters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Suppressed {
    pub basic: bool,
    pub self_test: bool,
}

impl BankScheme {
    pub(crate) const fn resolve(&self, portb: u8) -> Window {
        let mut bank = 0;
        let mut index = 0;
        while index < self.selectors.len() {
            if portb & (1 << self.selectors[index]) == 0 {
                bank |= 1 << index;
            }
            index += 1;
        }
        let cpu = portb & self.cpu == 0;
        let antic = portb & self.antic == 0;
        let extended = cpu || antic;
        Window {
            bank,
            cpu,
            antic,
            suppressed: Suppressed {
                basic: extended && self.suppresses_basic,
                self_test: extended && self.suppresses_self_test,
            },
        }
    }

    /// PORTB pins this decode samples, all of them pulled up.
    pub(crate) const fn mapping_mask(&self) -> u8 {
        let mut mask = self.cpu | self.antic;
        let mut index = 0;
        while index < self.selectors.len() {
            mask |= 1 << self.selectors[index];
            index += 1;
        }
        mask
    }
}
