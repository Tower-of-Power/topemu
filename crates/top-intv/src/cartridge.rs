// SPDX-License-Identifier: MPL-2.0
//! The description of a cartridge's address map (lib.rs note 7, plan D7).
//! The types and the file readers live in `top-cart`, next to those of the
//! other systems, where content identification can reach them.

pub use top_cart::intv::{
    Features, JLP_FLASH_ROW_WORDS, JLP_FLASH_ROWS_PER_SECTOR, JLP_FLASH_SECTOR_BYTES,
    JLP_FLASH_SECTOR_WORDS, JLP_MAX_FLASH_BYTES, JLP_MAX_FLASH_SECTORS, JlpConfig, JlpMode,
    MapDescription, MapError, RamRange, RomSegment, Use, Width, cfg, rom,
};

/// Mattel page write shared by a cartridge and the ECS. Both the address
/// and the key must name the same segment (see [`crate::ecs`], note 1).
#[must_use]
pub const fn page_select(address: u16, data: u16) -> Option<u8> {
    if address & 0x0fff == 0x0fff && data & 0xfff0 == address & 0xf000 | 0x0a50 {
        Some(data.to_le_bytes()[0] & 0x0f)
    } else {
        None
    }
}
