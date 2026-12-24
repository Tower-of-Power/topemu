// SPDX-License-Identifier: MPL-2.0
//! Console models and their options (crate header, overview).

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
