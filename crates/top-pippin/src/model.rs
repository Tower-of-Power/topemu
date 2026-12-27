// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin models and the Atmark memory expansion slot.
//!
//! # Memory map
//!
//! The CPU sees four 16 MiB windows. The frame buffer has its own address
//! range and contributes no bytes to these banks (reference, \[1] \[2]).
//!
//! ```text
//! base         bank    fitted RAM
//! 0x0000_0000    0     4 MiB on the board
//! 0x0100_0000    1     1 MiB on the board
//! 0x0200_0000    2     first bank of the module
//! 0x0300_0000    3     second bank of the module
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Module capacities are 2, 4, 8 and 16 MiB (secondary, \[1]). The
//!    references have no 2 MiB bank size. The model splits that module
//!    between two 1 MiB banks and fits each larger module in bank 2
//!    alone (deduction, U-5022).
//! 2. A module is fitted at launch. Writes to the size register at
//!    `0xF800_0018` do not change which addresses answer (reference, \[2]).
//!    The board's probe aliases and unanswered accesses apply to these
//!    windows too (crate notes 1 and 3).
//!
//! # Known unknowns
//!
//! U-5022 covers the bank wiring, aliases and other models' on-board RAM.
//! U-5025 covers the bus response when a bank is absent.
//!
//! # References
//!
//! - \[1] `docs/research/pippin/README.md` §§2.2–2.3, sources R1, R7 and R14.
//! - \[2] Board references 2 and 3, MAME `43299ee9`
//!   `src/mame/apple/pippin.cpp:99-140` and `DingusPPC` `82aa59be`
//!   `devices/memctrl/aspen.cpp:28-178`. See also `crate::bridge`, note 4.

/// One mebibyte.
pub const MIB: usize = 1024 * 1024;

/// Sizes of the memory expansion modules, in mebibytes.
pub const EXPANSION_MIB: [usize; 4] = [2, 4, 8, 16];

/// Sizes a RAM bank can have, in mebibytes; an absent bank has none. A 2 MB
/// module fills both banks of the expansion slot with 1 MB.
pub const BANK_MIB: [usize; 4] = [1, 4, 8, 16];

/// The three consoles. No Macintosh model belongs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    /// Bandai Pippin Atmark, Japan.
    Atmark,
    /// Bandai Pippin @WORLD, United States.
    AtWorld,
    /// Katz Media KMP 2000, Europe and Canada.
    Kmp2000,
}

impl Model {
    /// The two on-board RAM banks in bytes, where a source states them.
    /// `None` is U-5022. The frame buffer is not part of them.
    #[must_use]
    pub const fn onboard_banks(self) -> Option<[u32; 2]> {
        match self {
            Self::Atmark => Some([4 * MIB as u32, MIB as u32]),
            Self::AtWorld | Self::Kmp2000 => None,
        }
    }

    /// All four banks in bytes with a module of `module_mib` mebibytes in
    /// the expansion slot, 0 for none. `None` for a module that does not
    /// exist, and where [`Self::onboard_banks`] does not know.
    #[must_use]
    pub const fn banks(self, module_mib: usize) -> Option<[u32; 4]> {
        let Some([first, second]) = self.onboard_banks() else {
            return None;
        };
        let mib = MIB as u32;
        let (third, fourth) = match module_mib {
            0 => (0, 0),
            2 => (mib, mib),
            4 | 8 | 16 => (module_mib as u32 * mib, 0),
            _ => return None,
        };
        Some([first, second, third, fourth])
    }
}

/// Television standard chosen by the switch on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TvStandard {
    Ntsc,
    Pal,
}

impl TvStandard {
    /// Lines per frame (two interlaced fields).
    #[must_use]
    pub const fn lines_per_frame(self) -> u32 {
        match self {
            Self::Ntsc => 525,
            Self::Pal => 625,
        }
    }

    /// Field rate in hertz as an exact fraction `(numerator, denominator)`.
    #[must_use]
    pub const fn field_rate(self) -> (u32, u32) {
        match self {
            Self::Ntsc => (60_000, 1001),
            Self::Pal => (50, 1),
        }
    }
}

/// Which connector the picture is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Output {
    /// Progressive RGB monitor output.
    Vga,
    /// Interlaced composite or S-Video output.
    Television(TvStandard),
}
