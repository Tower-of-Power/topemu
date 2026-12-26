// SPDX-License-Identifier: MPL-2.0
//! Board variants, cold-entry options, DRAM at power-on and address decode
//! (notes 1, 2, 4 and 11 of the `top_core::a5200` header).
//!
//! The CPU and ANTIC see the same chip selects. All boundaries in `select`
//! fall on page boundaries, so `select_page` tabulates just the upper byte.
//! Register mirrors, cartridge hotspots and open bus still use the full address.

use top_state::file::{FillProfile, PowerOn};

use crate::controller::Device;

pub const DRAM_LEN: usize = 0x4000;

/// Cold DRAM contents.
///
/// Uncharged cells read as ones on one side of each sense amplifier and as
/// zeros on the other, so the array starts in address stripes, not in noise.
/// Four bytes of ones then four of zeros is the 5200 wiring pattern of
/// Altirra 4.40 (U-1951). The monitor clears only page zero and `$3000-$3CFF`,
/// so software sees the rest: uniform noise can hang a game that never did
/// on the console.
#[must_use]
pub const fn cold_dram(power: PowerOn, offset: usize) -> u8 {
    match power.profile {
        FillProfile::Ones => 0xff,
        FillProfile::Seeded if offset & 4 == 0 => 0xff,
        FillProfile::Zeros | FillProfile::Seeded => 0,
    }
}

pub const BIOS_LEN: usize = 0x0800;
/// SHA-1 of the stock monitors, C019156 then C019156A.
pub const STOCK_BIOS: [[u8; 20]; 2] = [
    [
        0x6a, 0xd7, 0xa1, 0xe8, 0xc9, 0xfa, 0xd4, 0x86, 0xfb, 0xec, 0x94, 0x98, 0xcb, 0x48, 0xbf,
        0x5b, 0xc3, 0xad, 0xc5, 0x30,
    ],
    [
        0x1d, 0x2a, 0x3f, 0x00, 0x10, 0x9d, 0x75, 0xd2, 0xd7, 0x9f, 0xec, 0xb5, 0x65, 0x77, 0x5e,
        0xb9, 0x5b, 0x7d, 0x04, 0xd5,
    ],
];

/// The physical 5200 board. Firmware revision is selected independently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Model {
    OriginalFourPort,
    #[default]
    UniversalFourPort,
    UniversalTwoPort,
}

impl Model {
    #[must_use]
    pub const fn ports(self) -> usize {
        match self {
            Self::OriginalFourPort | Self::UniversalFourPort => 4,
            Self::UniversalTwoPort => 2,
        }
    }
}

/// Firmware role selected by the caller. The tags are stable in boot identities
/// and movie headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FirmwareRole {
    Stock = 0,
    Testboot = 1,
    Open = 2,
}

/// Cold-entry options.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    pub model: Model,
    pub power: PowerOn,
    /// The device on each jack. A two-port board ignores jacks 3 and 4.
    pub jacks: [Device; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Select {
    Dram,
    Cart,
    Gtia,
    Antic,
    Pokey,
    Bios,
    Undriven,
}

#[must_use]
pub const fn select(address: u16) -> Select {
    match address {
        0x0000..=0x3fff => Select::Dram,
        0x4000..=0xbfff => Select::Cart,
        0xc000..=0xcfff => Select::Gtia,
        0xd400..=0xd4ff => Select::Antic,
        0xe800..=0xefff => Select::Pokey,
        0xf000..=0xffff => Select::Bios,
        _ => Select::Undriven,
    }
}

#[inline]
#[must_use]
pub fn select_page(address: u16) -> Select {
    static PAGES: [Select; 256] = {
        let mut pages = [Select::Undriven; 256];
        let mut page = 0_u16;
        while page < 256 {
            pages[page as usize] = select(page << 8);
            page += 1;
        }
        pages
    };
    PAGES[usize::from(address >> 8)]
}

#[test]
fn page_select_matches_board_decode_at_every_address() {
    for address in 0..=u16::MAX {
        assert!(select_page(address) == select(address), "${address:04X}");
    }
}
