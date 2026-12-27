// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin models (`Atmark`, `@WORLD`, `KMP 2000`) and memory expansion.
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
//! # Models
//!
//! | Model | Id | Region | Default TV (`choice`) | Stock RAM + FB | External SCSI |
//! |---|---|---|---|---|---|
//! | Bandai Pippin Atmark | `atmark` | Japan | NTSC (525/59.94) | 5 + 1 = 6 MiB | No |
//! | Bandai Pippin @WORLD | `atworld` | United States | NTSC (525/59.94) | 5 + 1 = 6 MiB | No |
//! | Katz Media KMP 2000 | `kmp2000` | Europe / Canada | PAL (625/50) | 7 + 1 = 8 MiB (`2 MiB` module, deduction) | Optional 50-pin |
//!
//! `Atmark` and `@WORLD` share the documented Pippin logic board (`secondary`,
//! \[1] §2.10: 66 MHz `PowerPC` 603, Aspen host bridge, Grand Central I/O
//! controller, Taos video with 1 MiB frame buffer, Brooktree `Bt856`/`Bt857`
//! encoder, AWACS audio codec, 128 KiB `Am29F010` flash, Cuda + VIA, and 4 MiB
//! plug-in ROM socket). `KMP 2000` is modelled on the same board layout as a
//! `choice` (U-5022, U-5083), with its optional external 50-pin SCSI port
//! recorded by [`Model::has_external_scsi`] while external SCSI remains
//! unmodelled (U-5055, U-5083).
//!
//! # Behaviour and quirks
//!
//! 1. Module capacities are 2, 4, 8 and 16 MiB (secondary, \[1]). The
//!    references have no 2 MiB bank size. The model splits that module
//!    between two 1 MiB banks and fits each larger module in bank 2
//!    alone (deduction, U-5022).
//! 2. Community listings report 6 MiB combined RAM/VRAM for `Atmark` and
//!    `@WORLD` and 8 MiB combined for `KMP 2000` (secondary, \[1]). Because
//!    `BANK_MIB` has no 3 MiB or 7 MiB bank size, representing the KMP 2000's
//!    8 MiB combined as the shared 5 MiB on-board banks plus a stock 2 MiB
//!    expansion module (`[4, 1, 1, 1]` MiB + 1 MiB frame buffer) is a
//!    deduction (`choice`, U-5022); motherboard DRAM verification remains
//!    open.
//! 3. A module is fitted at launch. Writes to the size register at
//!    `0xF800_0018` do not change which addresses answer (reference, \[2]).
//!    The board's probe aliases and unanswered accesses apply to these
//!    windows too (crate notes 1 and 3).
//! 4. Plug-in 4 MiB ROM boards are treated as interchangeable across consoles
//!    (deduction from \[1] §§2.9–2.10: `KMP 2000` is listed with ROM 1.3 in
//!    §2.10, while Open Firmware dumps in \[1] R13 show an `@WORLD` with 1.2
//!    and an `Atmark` with 1.3). The host selects `pippin.rom` explicitly
//!    without implicit fallback (plan decision D6).
//! 5. The documented board carries a `Bt856`/`Bt857` encoder (`reference` R7,
//!    `secondary` R8/R20, \[1] §2.3) and an NTSC/PAL output switch
//!    (`secondary` R1, \[1] §2.4). [`Model::tv_standard`] records a regional
//!    default (`choice`, U-5083; no factory default switch position per model
//!    is cited). Progressive VGA (`Output::Vga`) stays the active video output
//!    until interlaced television scan-out is modelled (U-5040, U-5041).
//!
//! # Known unknowns
//!
//! - U-5022 covers the bank wiring, aliases and board-photo confirmation of
//!   `@WORLD` and `KMP 2000` on-board RAM.
//! - U-5025 covers the bus response when a bank is absent.
//! - U-5083 covers undocumented silicon or strap differences between models
//!   (Aspen board ID/revision/GPIO pins, Taos version, PVR revision, factory
//!   output-switch position, and KMP 2000 board/external SCSI wiring).
//!
//! # References
//!
//! - \[1] `docs/research/pippin/README.md` §§2.2–2.4, 2.6, 2.9–2.10
//!   (lines 102, 121, 250–255), sources R1, R6, R7, R8, R11, R13, R14 and R20.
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Model {
    /// Bandai Pippin Atmark, Japan.
    #[default]
    Atmark,
    /// Bandai Pippin @WORLD, United States.
    AtWorld,
    /// Katz Media KMP 2000, Europe and Canada.
    Kmp2000,
}

impl Model {
    /// All three console models in display order, default first.
    pub const ALL: [Self; 3] = [Self::Atmark, Self::AtWorld, Self::Kmp2000];

    /// Stable lowercase identifier for settings, save files and movies.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Atmark => "atmark",
            Self::AtWorld => "atworld",
            Self::Kmp2000 => "kmp2000",
        }
    }

    /// Resolve a stable identifier produced by [`Self::id`].
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "atmark" => Some(Self::Atmark),
            "atworld" => Some(Self::AtWorld),
            "kmp2000" => Some(Self::Kmp2000),
            _ => None,
        }
    }

    /// Human-readable retail name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Atmark => "Pippin Atmark",
            Self::AtWorld => "Pippin @WORLD",
            Self::Kmp2000 => "Katz Media KMP 2000",
        }
    }

    /// Default television standard for this model (`choice`, U-5083).
    /// The documented board uses a Brooktree `Bt856`/`Bt857` encoder and an
    /// NTSC/PAL switch (`docs/research/pippin/README.md` §§2.3–2.4; U-5040,
    /// U-5041).
    #[must_use]
    pub const fn tv_standard(self) -> TvStandard {
        match self {
            Self::Atmark | Self::AtWorld => TvStandard::Ntsc,
            Self::Kmp2000 => TvStandard::Pal,
        }
    }

    /// Expansion module size fitted in a stock console, in mebibytes.
    /// Deduction for `Kmp2000` (5 MiB on-board RAM + 2 MiB module + 1 MiB
    /// video memory = 8 MiB combined; U-5022).
    #[must_use]
    pub const fn default_expansion_mib(self) -> usize {
        match self {
            Self::Atmark | Self::AtWorld => 0,
            Self::Kmp2000 => 2,
        }
    }

    /// Whether this model offered an external 50-pin SCSI connector
    /// (`docs/research/pippin/README.md` §§2.6, 2.10; external devices are
    /// not modelled yet, U-5055 / U-5083).
    #[must_use]
    pub const fn has_external_scsi(self) -> bool {
        matches!(self, Self::Kmp2000)
    }

    /// The two on-board RAM banks in bytes (4 MiB + 1 MiB on the reference
    /// board; board-photo confirmation for `@WORLD` and `KMP 2000` is
    /// U-5022). The 1 MiB frame buffer is separate.
    #[must_use]
    pub const fn onboard_banks(self) -> Option<[u32; 2]> {
        match self {
            Self::Atmark | Self::AtWorld | Self::Kmp2000 => Some([4 * MIB as u32, MIB as u32]),
        }
    }

    /// All four banks in bytes with a module of `module_mib` mebibytes in
    /// the expansion slot, 0 for none. `None` for a module that does not
    /// exist.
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
