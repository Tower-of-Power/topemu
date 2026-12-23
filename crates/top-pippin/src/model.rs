// SPDX-License-Identifier: MPL-2.0
//! Console models and their options (crate header, overview).

/// One mebibyte.
pub const MIB: usize = 1024 * 1024;

/// Sizes of the memory expansion modules, in mebibytes.
pub const EXPANSION_MIB: [usize; 4] = [2, 4, 8, 16];

/// Most RAM the chipset decodes, on-board plus expansion.
pub const RAM_LIMIT: usize = 32 * MIB;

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
    /// On-board RAM in bytes, where a source states it. `None` is U-5022.
    #[must_use]
    pub const fn onboard_ram(self) -> Option<usize> {
        match self {
            Self::Atmark => Some(6 * MIB),
            Self::AtWorld | Self::Kmp2000 => None,
        }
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
