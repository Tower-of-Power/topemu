// SPDX-License-Identifier: MPL-2.0
//! Address decode of the processor bus.
//!
//! The table and its evidence are in the crate header.

/// The unit a 24-bit address selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// Chip RAM; the offset is the address.
    ChipRam,
    /// The Kickstart ROM seen at `$000000` while the overlay is active.
    Overlay,
    /// Expansion memory space, empty on the stock console.
    Expansion,
    /// Akiko.
    Akiko,
    /// The first interface adapter, on odd bytes.
    CiaA,
    /// The second interface adapter, on even bytes.
    CiaB,
    /// The serial identification of the board.
    Identification,
    /// Custom chip registers.
    Custom,
    /// The extended ROM.
    ExtendedRom,
    /// Autoconfiguration space.
    Autoconfig,
    /// Diagnostic and expansion ROM space.
    DiagnosticRom,
    /// The Kickstart ROM.
    Kickstart,
    /// No unit is documented at the address (`U-4907`).
    Unmapped,
}

impl Region {
    /// Whether the stock console has something at the address. The value of
    /// a read is [`UNANSWERED`] where it has not. The expansion bay can put a
    /// unit in the expansion, autoconfiguration and diagnostic ROM ranges.
    #[must_use]
    pub const fn answers(self) -> bool {
        !matches!(
            self,
            Self::Unmapped | Self::Expansion | Self::Autoconfig | Self::DiagnosticRom
        )
    }
}

/// The value read where no unit answers (crate header, quirk 3; `U-4907`).
pub const UNANSWERED: u32 = 0;

/// Mask of the address lines the EC020 drives.
pub const ADDRESS_MASK: u32 = 0x00FF_FFFF;
/// Bytes of the Kickstart image that the overlay shows at `$000000`.
pub const OVERLAY_BYTES: u32 = 0x0008_0000;

/// The unit `address` selects. `overlay` is the level of the overlay
/// line.
#[must_use]
pub const fn decode(address: u32, overlay: bool) -> Region {
    let address = address & ADDRESS_MASK;
    match address {
        0x00_0000..=0x1F_FFFF => {
            if overlay && address < OVERLAY_BYTES {
                Region::Overlay
            } else {
                Region::ChipRam
            }
        }
        0x20_0000..=0x9F_FFFF => Region::Expansion,
        0xB8_0000..=0xB8_7FFF => Region::Akiko,
        0xBE_0000..=0xBF_FFFF => {
            if address & 0x2000 == 0 {
                Region::CiaB
            } else {
                Region::CiaA
            }
        }
        0xB9_0000..=0xB9_FFFF | 0xC0_0000..=0xCF_FFFF | 0xDF_0000..=0xDF_FFFF => Region::Custom,
        0xDD_0000..=0xDE_FFFF => Region::Identification,
        0xB0_0000..=0xB7_FFFF | 0xE0_0000..=0xE7_FFFF => Region::ExtendedRom,
        0xE8_0000..=0xEF_FFFF => Region::Autoconfig,
        0xF0_0000..=0xF7_FFFF => Region::DiagnosticRom,
        0xA8_0000..=0xAF_FFFF | 0xF8_0000..=0xFF_FFFF => Region::Kickstart,
        _ => Region::Unmapped,
    }
}

/// The register an interface adapter sees for `address` (`A11..A8`).
#[must_use]
pub const fn cia_register(address: u32) -> u8 {
    let [_, _, high, _] = address.to_be_bytes();
    high & 0x0F
}

/// The custom chip register offset for `address`.
#[must_use]
pub const fn custom_register(address: u32) -> top_aga::regs::Reg {
    let [_, _, high, low] = address.to_be_bytes();
    top_aga::regs::Reg::new(u16::from_be_bytes([high, low]))
}
