// SPDX-License-Identifier: MPL-2.0
//! Console profiles: region, broadcast standard, language, video cable.
//!
//! The region, the language and the broadcast standard live in the factory
//! partition of the flash ROM as single ASCII digits; the family writes
//! them when it generates a flash image (plan decision D11). Reference 4 of
//! the crate header reads the first five characters of the partition:
//! `00000` is a Japanese console, `00110` a North American one and `00211` a
//! European one, which are two zeros, the region, the language and the
//! broadcast standard. The remaining fields of the partition are U-5282.
//!
//! The cable is sensed by the program on bits 9..8 of the processor's
//! general port data register. Consensus \[4].
//!
//! | Bits 9..8 | Cable |
//! |---|---|
//! | 0 | VGA (31 kHz, progressive) |
//! | 2 | RGB (15 kHz) |
//! | 3 | Composite or S-video (15 kHz) |
//!
//! Value 1 is not produced by any cable sold; what the boot ROM does with
//! it is not recorded.

use top_state::pod_struct;

/// Console region, as stored in the flash factory partition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConsoleRegion {
    /// Japan and the rest of Asia.
    #[default]
    Japan,
    /// North America.
    NorthAmerica,
    /// Europe and the other PAL territories.
    Europe,
}

impl ConsoleRegion {
    /// The digit stored in the flash factory partition.
    #[must_use]
    pub const fn flash_digit(self) -> u8 {
        match self {
            Self::Japan => b'0',
            Self::NorthAmerica => b'1',
            Self::Europe => b'2',
        }
    }

    /// The area symbol a disc must carry for this console.
    #[must_use]
    pub const fn area_symbol(self) -> u8 {
        match self {
            Self::Japan => b'J',
            Self::NorthAmerica => b'U',
            Self::Europe => b'E',
        }
    }
}

/// Broadcast standard, as stored in the flash factory partition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Broadcast {
    /// NTSC.
    #[default]
    Ntsc,
    /// PAL.
    Pal,
    /// PAL-M (525 lines, PAL colour).
    PalM,
    /// PAL-N.
    PalN,
}

impl Broadcast {
    /// The digit stored in the flash factory partition.
    #[must_use]
    pub const fn flash_digit(self) -> u8 {
        match self {
            Self::Ntsc => b'0',
            Self::Pal => b'1',
            Self::PalM => b'2',
            Self::PalN => b'3',
        }
    }
}

/// System language, as stored in the flash.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Language {
    /// Japanese.
    #[default]
    Japanese,
    /// English.
    English,
    /// German.
    German,
    /// French.
    French,
    /// Spanish.
    Spanish,
    /// Italian.
    Italian,
}

impl Language {
    /// The digit stored in the flash factory partition.
    #[must_use]
    pub const fn flash_digit(self) -> u8 {
        match self {
            Self::Japanese => b'0',
            Self::English => b'1',
            Self::German => b'2',
            Self::French => b'3',
            Self::Spanish => b'4',
            Self::Italian => b'5',
        }
    }
}

/// The video cable plugged into the console.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Cable {
    /// VGA box: 31 kHz progressive.
    Vga,
    /// RGB: 15 kHz.
    Rgb,
    /// Composite or S-video: 15 kHz.
    #[default]
    Composite,
}

impl Cable {
    /// The level of bits 9..8 of the general port, in place.
    #[must_use]
    pub const fn port_bits(self) -> u16 {
        match self {
            Self::Vga => 0x0000,
            Self::Rgb => 0x0200,
            Self::Composite => 0x0300,
        }
    }
}

/// A console as the user configures it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ConsoleProfile {
    /// Region.
    pub region: ConsoleRegion,
    /// Broadcast standard.
    pub broadcast: Broadcast,
    /// System language.
    pub language: Language,
    /// Video cable.
    pub cable: Cable,
}

impl ConsoleProfile {
    /// The usual retail console of a region with the composite cable.
    #[must_use]
    pub const fn retail(region: ConsoleRegion) -> Self {
        match region {
            ConsoleRegion::Japan => Self {
                region,
                broadcast: Broadcast::Ntsc,
                language: Language::Japanese,
                cable: Cable::Composite,
            },
            ConsoleRegion::NorthAmerica => Self {
                region,
                broadcast: Broadcast::Ntsc,
                language: Language::English,
                cable: Cable::Composite,
            },
            ConsoleRegion::Europe => Self {
                region,
                broadcast: Broadcast::Pal,
                language: Language::English,
                cable: Cable::Composite,
            },
        }
    }
}

/// Board-level latches that are not inside a chip: the cable levels as
/// last presented to the general port. Declared now so the machine crate
/// has a state structure to register at integration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BoardState {
    /// Bits 9..8 of the general port as driven by the cable.
    pub cable_bits: u16,
}

pod_struct!(BoardState {
    1 => cable_bits: u16,
});
