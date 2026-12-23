// SPDX-License-Identifier: MPL-2.0
//! The system identification block at the start of a Saturn disc.
//!
//! The first sector of the data track begins with a 256-byte block that the
//! boot ROM reads before it starts the initial program. Official: the disc
//! format specification sheet (named in `docs/research/saturn/README.md`,
//! sources). The offsets below were written without the page open and are
//! confirmed in research ticket R-01. All text fields are ASCII padded with
//! spaces; the numbers are big-endian.
//!
//! ```text
//! 00  16  hardware identifier, "SEGA SEGASATURN "
//! 10  16  maker identifier
//! 20  10  product number
//! 2A   6  version
//! 30   8  release date, YYYYMMDD
//! 38   8  device information, such as "CD-1/1"
//! 40  10  compatible area symbols, then 6 spaces
//! 50  16  compatible peripherals
//! 60 112  title
//! D0  16  reserved
//! E0   4  size of the initial program
//! E4   4  reserved
//! E8   4  master stack address (0 selects the default)
//! EC   4  slave stack address (0 selects the default)
//! F0   4  load address of the first read file
//! F4   4  size of the first read file
//! F8   8  reserved
//! ```
//!
//! The security code and the area code blocks that follow this block, and
//! the comparison the boot ROM makes with them, are not modelled here: the
//! boot ROM itself performs it on the sectors the disc supplies.

/// Size of the block in bytes.
pub const BYTES: usize = 0x100;
/// The hardware identifier that marks a Saturn disc.
pub const HARDWARE_ID: &[u8; 16] = b"SEGA SEGASATURN ";
/// Number of area symbol positions.
pub const AREA_SYMBOLS: usize = 10;

/// The fields of the block that the host uses to recognise a disc and to
/// choose a console profile. Text fields keep their padding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemArea {
    pub maker: [u8; 16],
    pub product: [u8; 10],
    pub version: [u8; 6],
    pub release_date: [u8; 8],
    pub device: [u8; 8],
    pub areas: [u8; AREA_SYMBOLS],
    pub peripherals: [u8; 16],
    pub title: [u8; 112],
    pub initial_program_bytes: u32,
    pub master_stack: u32,
    pub slave_stack: u32,
    pub first_read_address: u32,
    pub first_read_bytes: u32,
}

impl SystemArea {
    /// Read the block. Returns `None` when the hardware identifier does not
    /// match, which is how a disc of another system is told apart.
    #[must_use]
    pub fn parse(block: &[u8; BYTES]) -> Option<Self> {
        if block[..16] != HARDWARE_ID[..] {
            return None;
        }
        let long = |offset: usize| {
            u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ])
        };
        let mut area = Self {
            maker: [0; 16],
            product: [0; 10],
            version: [0; 6],
            release_date: [0; 8],
            device: [0; 8],
            areas: [0; AREA_SYMBOLS],
            peripherals: [0; 16],
            title: [0; 112],
            initial_program_bytes: long(0xE0),
            master_stack: long(0xE8),
            slave_stack: long(0xEC),
            first_read_address: long(0xF0),
            first_read_bytes: long(0xF4),
        };
        area.maker.copy_from_slice(&block[0x10..0x20]);
        area.product.copy_from_slice(&block[0x20..0x2A]);
        area.version.copy_from_slice(&block[0x2A..0x30]);
        area.release_date.copy_from_slice(&block[0x30..0x38]);
        area.device.copy_from_slice(&block[0x38..0x40]);
        area.areas.copy_from_slice(&block[0x40..0x4A]);
        area.peripherals.copy_from_slice(&block[0x50..0x60]);
        area.title.copy_from_slice(&block[0x60..0xD0]);
        Some(area)
    }

    /// The disc lists this area symbol (see
    /// [`Profile::area_symbol`](crate::profile::Profile::area_symbol)).
    #[must_use]
    pub fn accepts(&self, symbol: u8) -> bool {
        self.areas.contains(&symbol)
    }
}
