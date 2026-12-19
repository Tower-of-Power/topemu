// SPDX-License-Identifier: MPL-2.0
//! Read-only system-panel inspectors for the Neo Geo cartridge family
//! (T-NEO-DBG6, #944).
//!
//! Pure, `no_std`, side-effect-free decoders over board inputs and BIOS-defined
//! memory layouts. Nothing here interprets game data during emulation; only
//! the debugger reads these views.
//!
//! # Specifications and confidence
//!
//! - **Hard DIP classes** ([`DIP_SWITCHES`]): S-NG-MVS ([`super::mvs`],
//!   quirk 2, plan D8, U-2450). Bits 6 and 7 are live inputs; bits 0 to 5 are
//!   boot-class inputs.
//! - **Debug DIPs pointer** ([`resolve_debug_dip_pointer`]): S-NG-SYS
//!   ([`super::board`], "Debug DIPs", U-2412). 32-bit big-endian pointer stored
//!   at cartridge header offset `$00010E` pointing to two bytes in 68000 work
//!   RAM. Confidence: `single-source (FBNeo)`. Note that S-NG-MVS quirk 8 also
//!   documents `$00010E` as a backup-RAM block pointer, so callers accept the
//!   pointer only when both bytes fall inside 68000 work RAM
//!   (`$100000..=$1FFFFF`).
//! - **Backup RAM layout** ([`parse_backup_ram`]): S-NG-MVS ([`super::mvs`],
//!   quirk 8, U-2452). BIOS-defined layout; hardware never interprets it.
//!   Confidence: `single-source (neogeodev wiki)`. Undocumented sub-fields
//!   inside soft DIPs, cabinet settings and bookkeeping are exposed as raw
//!   bytes rather than guessed.
//! - **Memory-card format** ([`parse_card_format`]): S-NG-MVS
//!   ([`super::card`], "Card format"). BIOS-defined 64-byte blocks with header
//!   (block 0) and 16-entry directory (block 1 at `$40..=$7F`). Confidence:
//!   `single-source (neogeodev wiki)`. The exact byte offsets of the two FAT
//!   copies are not pinned in [`super::card`], so FAT entries are not decoded
//!   here.

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use top_cart::neogeo::{HEADER_MAGIC, HEADER_MAGIC_OFFSET};

use crate::{
    board::{BACKUP_RAM_BYTES, MEMCARD_BYTES, WORK_RAM_BYTES},
    mvs,
};

/// Cartridge header offset of the 32-bit big-endian Debug DIP pointer (S-NG-SYS, U-2412).
pub const DEBUG_DIP_PTR_OFFSET: usize = 0x010e;
/// First address of 68000 work RAM.
pub const WORK_RAM_START: u32 = 0x10_0000;
/// Last address of the 68000 work RAM mirror window.
pub const WORK_RAM_MIRROR_END: u32 = 0x1f_ffff;

/// Backup RAM BIOS-defined layout offsets (S-NG-MVS quirk 8, U-2452).
pub const BACKUP_SIGNATURE_OFFSET: usize = 0x0010;
pub const BACKUP_SIGNATURE_LEN: usize = 16;
pub const BACKUP_CREDITS_OFFSET: usize = 0x0034;
pub const BACKUP_CABINET_SETTINGS_OFFSET: usize = 0x003a;
pub const BACKUP_CABINET_SETTINGS_LEN: usize = 13;
pub const BACKUP_DATE_OFFSET: usize = 0x0104;
pub const BACKUP_SELECTED_SLOT_OFFSET: usize = 0x0108;
pub const BACKUP_MARQUEE_OFFSET: usize = 0x0109;
pub const BACKUP_SLOT_INFO_OFFSET: usize = 0x0124;
pub const BACKUP_SLOT_START_DATE_OFFSET: usize = 0x0144;
pub const BACKUP_SOFT_DIPS_OFFSET: usize = 0x0220;
pub const BACKUP_GAME_NAMES_OFFSET: usize = 0x02a0;
pub const BACKUP_SLOT_COUNT: usize = 8;
pub const BACKUP_SOFT_DIP_LEN: usize = 16;
pub const BACKUP_GAME_NAME_LEN: usize = 16;
pub const BACKUP_BOOKKEEPING_OFFSET: usize = 0x8320;
pub const BACKUP_BOOKKEEPING_END: usize = 0xa4a0;
pub const BACKUP_BOOKKEEPING_PREFIX_LEN: usize = 32;

/// Memory-card BIOS-defined header and directory offsets (S-NG-MVS card format).
pub const CARD_SIZE_WORD_OFFSET: usize = 0x0a;
pub const CARD_FAT_CHECKSUM_0_OFFSET: usize = 0x0d;
pub const CARD_FAT_CHECKSUM_1_OFFSET: usize = 0x0e;
pub const CARD_USER_NAME_FLAG_OFFSET: usize = 0x0f;
pub const CARD_USER_NAME_OFFSET: usize = 0x10;
pub const CARD_USER_NAME_LEN: usize = 16;
pub const CARD_MAGIC_OFFSET: usize = 0x20;
pub const CARD_MAGIC_LEN: usize = 16;
pub const CARD_REGION_OFFSET: usize = 0x30;
pub const CARD_DIRECTORY_OFFSET: usize = 0x40;
pub const CARD_DIRECTORY_ENTRIES: usize = 16;
pub const CARD_DIRECTORY_ENTRY_LEN: usize = 4;

/// Plan D8 class of a hard DIP switch (S-NG-MVS quirk 2, U-2450).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DipClass {
    /// Fixed at boot; changing requires a new boot.
    Boot,
    /// May change live during a session through a timestamped input event.
    Live,
}

/// Static description of one MVS hard DIP switch at `$300001` (active low).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DipDescriptor {
    /// Bit index in the DIP byte (`0..=7`).
    pub bit: u8,
    /// Physical switch number printed on the board (`1..=8`).
    pub switch_num: u8,
    /// Human-readable function name from S-NG-MVS.
    pub name: &'static str,
    /// Whether the switch may change live or only at boot.
    pub class: DipClass,
}

/// All eight MVS hard DIP switches in bit order (`0..=7`).
pub const DIP_SWITCHES: [DipDescriptor; 8] = [
    DipDescriptor {
        bit: 0,
        switch_num: 1,
        name: "Setting mode",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 1,
        switch_num: 2,
        name: "Cabinet / coin chutes",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 2,
        switch_num: 3,
        name: "Mahjong panel",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 3,
        switch_num: 4,
        name: "Link ID bit 0",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 4,
        switch_num: 5,
        name: "Link ID bit 1",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 5,
        switch_num: 6,
        name: "Link enable",
        class: DipClass::Boot,
    },
    DipDescriptor {
        bit: 6,
        switch_num: 7,
        name: "Free play",
        class: DipClass::Live,
    },
    DipDescriptor {
        bit: 7,
        switch_num: 8,
        name: "Freeze",
        class: DipClass::Live,
    },
];

const _: () = {
    let mut live_mask = 0u8;
    let mut i = 0;
    while i < DIP_SWITCHES.len() {
        let d = DIP_SWITCHES[i];
        assert!(d.bit as usize == i);
        assert!(d.switch_num as usize == i + 1);
        if matches!(d.class, DipClass::Live) {
            live_mask |= 1u8 << d.bit;
        }
        i += 1;
    }
    assert!(live_mask == mvs::DIP_LIVE_MASK);
    assert!(BACKUP_BOOKKEEPING_END <= BACKUP_RAM_BYTES);
    assert!(
        CARD_DIRECTORY_OFFSET + CARD_DIRECTORY_ENTRIES * CARD_DIRECTORY_ENTRY_LEN <= MEMCARD_BYTES
    );
};

/// Resolve the 32-bit big-endian Debug DIP pointer at cartridge header offset
/// `$00010E` when the `"NEO-GEO"` signature is present and both target bytes
/// reside inside the 68000 work-RAM range `$100000..=$1FFFFF` (S-NG-SYS, U-2412).
#[must_use]
pub fn resolve_debug_dip_pointer(p: &[u8]) -> Option<u32> {
    if p.get(HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + HEADER_MAGIC.len())
        != Some(HEADER_MAGIC.as_slice())
    {
        return None;
    }
    let raw = p.get(DEBUG_DIP_PTR_OFFSET..DEBUG_DIP_PTR_OFFSET + 4)?;
    let ptr = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let second = ptr.checked_add(1)?;
    let in_work_ram = |addr: u32| (WORK_RAM_START..=WORK_RAM_MIRROR_END).contains(&addr);
    (in_work_ram(ptr) && in_work_ram(second)).then_some(ptr)
}

/// Map a validated work-RAM address in `$100000..=$1FFFFF` to its offset in the
/// 64 KiB work-RAM block.
#[must_use]
pub const fn work_ram_offset(addr: u32) -> Option<usize> {
    if addr < WORK_RAM_START || addr > WORK_RAM_MIRROR_END {
        return None;
    }
    Some((addr as usize) & (WORK_RAM_BYTES - 1))
}

/// Read-only BIOS-defined view of one slot entry in MVS backup RAM.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupSlotInfo {
    /// Slot index (`0..=7`).
    pub slot: u8,
    /// Game NGH number at `$D00124 + 4*slot` (big-endian BCD).
    pub ngh: u16,
    /// Raw trailing two bytes of the `$D00124 + 4*slot` entry (block number).
    pub block: u16,
    /// Bookkeeping start date at `$D00144 + 4*slot`.
    pub start_date: [u8; 4],
    /// Raw 16-byte soft DIP block at `$D00220 + 16*slot`.
    pub soft_dips: [u8; BACKUP_SOFT_DIP_LEN],
    /// ASCII-sanitized game name at `$D002A0 + 16*slot`.
    pub game_name: String,
}

/// Read-only BIOS-defined summary of the 64 KiB MVS backup RAM (S-NG-MVS quirk 8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupRamView {
    pub signature_present: bool,
    pub signature: [u8; BACKUP_SIGNATURE_LEN],
    pub credits_bcd: [u8; 2],
    pub cabinet_settings: [u8; BACKUP_CABINET_SETTINGS_LEN],
    pub date_bytes: [u8; 4],
    pub selected_slot: u8,
    pub marquee_state: u8,
    pub slots: Vec<BackupSlotInfo>,
    pub bookkeeping_nonzero: bool,
    pub bookkeeping_prefix: [u8; BACKUP_BOOKKEEPING_PREFIX_LEN],
}

/// Parse the informational BIOS-defined backup RAM layout without mutating it.
/// Missing trailing bytes (when `bytes` is shorter than 64 KiB) read as zero.
#[must_use]
pub fn parse_backup_ram(bytes: &[u8]) -> BackupRamView {
    let byte = |offset: usize| bytes.get(offset).copied().unwrap_or(0);
    let mut signature = [0u8; BACKUP_SIGNATURE_LEN];
    for (i, out) in signature.iter_mut().enumerate() {
        *out = byte(BACKUP_SIGNATURE_OFFSET + i);
    }
    let mut cabinet_settings = [0u8; BACKUP_CABINET_SETTINGS_LEN];
    for (i, out) in cabinet_settings.iter_mut().enumerate() {
        *out = byte(BACKUP_CABINET_SETTINGS_OFFSET + i);
    }
    let date_bytes = [
        byte(BACKUP_DATE_OFFSET),
        byte(BACKUP_DATE_OFFSET + 1),
        byte(BACKUP_DATE_OFFSET + 2),
        byte(BACKUP_DATE_OFFSET + 3),
    ];
    let mut slots = Vec::with_capacity(BACKUP_SLOT_COUNT);
    for i in 0..BACKUP_SLOT_COUNT {
        let info_off = BACKUP_SLOT_INFO_OFFSET + i * 4;
        let ngh = u16::from_be_bytes([byte(info_off), byte(info_off + 1)]);
        let block = u16::from_be_bytes([byte(info_off + 2), byte(info_off + 3)]);
        let date_off = BACKUP_SLOT_START_DATE_OFFSET + i * 4;
        let start_date = [
            byte(date_off),
            byte(date_off + 1),
            byte(date_off + 2),
            byte(date_off + 3),
        ];
        let mut soft_dips = [0u8; BACKUP_SOFT_DIP_LEN];
        for (j, out) in soft_dips.iter_mut().enumerate() {
            *out = byte(BACKUP_SOFT_DIPS_OFFSET + i * BACKUP_SOFT_DIP_LEN + j);
        }
        let mut raw_name = [0u8; BACKUP_GAME_NAME_LEN];
        for (j, out) in raw_name.iter_mut().enumerate() {
            *out = byte(BACKUP_GAME_NAMES_OFFSET + i * BACKUP_GAME_NAME_LEN + j);
        }
        slots.push(BackupSlotInfo {
            slot: u8::try_from(i).unwrap_or(u8::MAX),
            ngh,
            block,
            start_date,
            soft_dips,
            game_name: sanitize_ascii(&raw_name),
        });
    }
    let bookkeeping_end = BACKUP_BOOKKEEPING_END.min(bytes.len());
    let bookkeeping_nonzero = bytes
        .get(BACKUP_BOOKKEEPING_OFFSET..bookkeeping_end)
        .is_some_and(|slice| slice.iter().any(|&b| b != 0));
    let mut bookkeeping_prefix = [0u8; BACKUP_BOOKKEEPING_PREFIX_LEN];
    for (i, out) in bookkeeping_prefix.iter_mut().enumerate() {
        *out = byte(BACKUP_BOOKKEEPING_OFFSET + i);
    }
    BackupRamView {
        signature_present: signature.iter().any(|&b| b != 0),
        signature,
        credits_bcd: [byte(BACKUP_CREDITS_OFFSET), byte(BACKUP_CREDITS_OFFSET + 1)],
        cabinet_settings,
        date_bytes,
        selected_slot: byte(BACKUP_SELECTED_SLOT_OFFSET),
        marquee_state: byte(BACKUP_MARQUEE_OFFSET),
        slots,
        bookkeeping_nonzero,
        bookkeeping_prefix,
    }
}

/// One occupied directory entry on a Neo Geo JEIDA memory card.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardSaveEntry {
    /// Save number (`0..=15`; `0xFF` entries are omitted as free).
    pub save_number: u8,
    /// Game NGH number (big-endian BCD word).
    pub ngh: u16,
    /// First 64-byte block of the save chain.
    pub first_block: u8,
}

/// Memory-card save entries grouped under one NGH identifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardNghGroup {
    pub ngh: u16,
    pub saves: Vec<CardSaveEntry>,
}

/// Read-only BIOS-defined header and directory view of a 2 KiB memory card
/// (S-NG-MVS card format).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardFormatView {
    pub size_word: u16,
    pub fat_checksums: [u8; 2],
    pub user_name_flag: u8,
    pub user_name: String,
    pub magic: [u8; CARD_MAGIC_LEN],
    pub region: u8,
    pub saves_by_ngh: Vec<CardNghGroup>,
    pub free_entries: u8,
}

/// Parse the informational BIOS-defined header and directory of a memory card.
/// FAT chain entries are intentionally not decoded because the FAT copy offsets
/// are not pinned in [`super::card`].
#[must_use]
pub fn parse_card_format(bytes: &[u8]) -> CardFormatView {
    let byte = |offset: usize| bytes.get(offset).copied().unwrap_or(0);
    let size_word =
        u16::from_be_bytes([byte(CARD_SIZE_WORD_OFFSET), byte(CARD_SIZE_WORD_OFFSET + 1)]);
    let mut raw_name = [0u8; CARD_USER_NAME_LEN];
    for (i, out) in raw_name.iter_mut().enumerate() {
        *out = byte(CARD_USER_NAME_OFFSET + i);
    }
    let mut magic = [0u8; CARD_MAGIC_LEN];
    for (i, out) in magic.iter_mut().enumerate() {
        *out = byte(CARD_MAGIC_OFFSET + i);
    }
    let mut groups: BTreeMap<u16, Vec<CardSaveEntry>> = BTreeMap::new();
    let mut free_entries = 0u8;
    for i in 0..CARD_DIRECTORY_ENTRIES {
        let off = CARD_DIRECTORY_OFFSET + i * CARD_DIRECTORY_ENTRY_LEN;
        let save_number = byte(off);
        if save_number == 0xff {
            free_entries = free_entries.saturating_add(1);
            continue;
        }
        let ngh = u16::from_be_bytes([byte(off + 1), byte(off + 2)]);
        let first_block = byte(off + 3);
        groups.entry(ngh).or_default().push(CardSaveEntry {
            save_number,
            ngh,
            first_block,
        });
    }
    let saves_by_ngh = groups
        .into_iter()
        .map(|(ngh, saves)| CardNghGroup { ngh, saves })
        .collect();
    CardFormatView {
        size_word,
        fat_checksums: [
            byte(CARD_FAT_CHECKSUM_0_OFFSET),
            byte(CARD_FAT_CHECKSUM_1_OFFSET),
        ],
        user_name_flag: byte(CARD_USER_NAME_FLAG_OFFSET),
        user_name: sanitize_ascii(&raw_name),
        magic,
        region: byte(CARD_REGION_OFFSET),
        saves_by_ngh,
        free_entries,
    }
}

/// Convert a fixed-width BIOS ASCII label to a trimmed printable string.
fn sanitize_ascii(raw: &[u8]) -> String {
    let mut out = String::new();
    for &b in raw {
        if b == 0 {
            break;
        }
        if (0x20..=0x7e).contains(&b) {
            out.push(char::from(b));
        } else {
            out.push('.');
        }
    }
    let trimmed_len = out.trim_end().len();
    out.truncate(trimmed_len);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn dip_descriptors_match_live_mask_and_switch_order() {
        let mut live_bits = 0u8;
        for (i, d) in DIP_SWITCHES.iter().enumerate() {
            assert_eq!(usize::from(d.bit), i);
            assert_eq!(usize::from(d.switch_num), i + 1);
            if d.class == DipClass::Live {
                live_bits |= 1 << d.bit;
            }
        }
        assert_eq!(live_bits, mvs::DIP_LIVE_MASK);
        assert_eq!(DIP_SWITCHES[0].class, DipClass::Boot);
        assert_eq!(DIP_SWITCHES[5].class, DipClass::Boot);
        assert_eq!(DIP_SWITCHES[6].class, DipClass::Live);
        assert_eq!(DIP_SWITCHES[7].class, DipClass::Live);
    }

    #[test]
    fn resolve_debug_dip_pointer_validates_magic_and_work_ram_bounds() {
        let mut p = vec![0u8; 0x200];
        // No magic yet.
        p[DEBUG_DIP_PTR_OFFSET..DEBUG_DIP_PTR_OFFSET + 4]
            .copy_from_slice(&0x0010_fd80u32.to_be_bytes());
        assert_eq!(resolve_debug_dip_pointer(&p), None);

        // Valid pointer inside work RAM.
        p[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + HEADER_MAGIC.len()]
            .copy_from_slice(&HEADER_MAGIC);
        assert_eq!(resolve_debug_dip_pointer(&p), Some(0x0010_fd80));
        assert_eq!(work_ram_offset(0x0010_fd80), Some(0xfd80));

        // Pointer outside work RAM or wrapping off mirror end is rejected.
        p[DEBUG_DIP_PTR_OFFSET..DEBUG_DIP_PTR_OFFSET + 4]
            .copy_from_slice(&0x00d0_0100u32.to_be_bytes());
        assert_eq!(resolve_debug_dip_pointer(&p), None);
        p[DEBUG_DIP_PTR_OFFSET..DEBUG_DIP_PTR_OFFSET + 4]
            .copy_from_slice(&0x001f_ffffu32.to_be_bytes());
        assert_eq!(resolve_debug_dip_pointer(&p), None);
        assert_eq!(
            resolve_debug_dip_pointer(&p[..DEBUG_DIP_PTR_OFFSET + 3]),
            None
        );
    }

    #[test]
    fn parse_backup_ram_extracts_signature_credits_slots_and_bookkeeping() {
        let mut ram = vec![0u8; BACKUP_RAM_BYTES];
        ram[BACKUP_SIGNATURE_OFFSET..BACKUP_SIGNATURE_OFFSET + 6].copy_from_slice(b"BACKUP");
        ram[BACKUP_CREDITS_OFFSET] = 0x03;
        ram[BACKUP_CREDITS_OFFSET + 1] = 0x12;
        ram[BACKUP_DATE_OFFSET..BACKUP_DATE_OFFSET + 4].copy_from_slice(&[0x26, 0x12, 0x19, 0x06]);
        ram[BACKUP_SELECTED_SLOT_OFFSET] = 1;
        ram[BACKUP_MARQUEE_OFFSET] = 0x02;
        // Slot 0: NGH $0055, block 1, soft DIPs, name.
        ram[BACKUP_SLOT_INFO_OFFSET..BACKUP_SLOT_INFO_OFFSET + 4]
            .copy_from_slice(&[0x00, 0x55, 0x00, 0x01]);
        ram[BACKUP_SLOT_START_DATE_OFFSET..BACKUP_SLOT_START_DATE_OFFSET + 4]
            .copy_from_slice(&[0x26, 0x01, 0x05, 0x01]);
        ram[BACKUP_SOFT_DIPS_OFFSET] = 0x5a;
        ram[BACKUP_GAME_NAMES_OFFSET..BACKUP_GAME_NAMES_OFFSET + 9].copy_from_slice(b"TEST GAME");
        ram[BACKUP_BOOKKEEPING_OFFSET] = 0x42;

        let view = parse_backup_ram(&ram);
        assert!(view.signature_present);
        assert_eq!(view.credits_bcd, [0x03, 0x12]);
        assert_eq!(view.date_bytes, [0x26, 0x12, 0x19, 0x06]);
        assert_eq!(view.selected_slot, 1);
        assert_eq!(view.marquee_state, 2);
        assert_eq!(view.slots.len(), 8);
        assert_eq!(view.slots[0].ngh, 0x0055);
        assert_eq!(view.slots[0].block, 1);
        assert_eq!(view.slots[0].start_date, [0x26, 0x01, 0x05, 0x01]);
        assert_eq!(view.slots[0].soft_dips[0], 0x5a);
        assert_eq!(view.slots[0].game_name, "TEST GAME");
        assert!(view.bookkeeping_nonzero);
        assert_eq!(view.bookkeeping_prefix[0], 0x42);
    }

    #[test]
    fn parse_card_format_groups_saves_by_ngh_and_skips_free_entries() {
        let mut card = vec![0u8; MEMCARD_BYTES];
        card[CARD_SIZE_WORD_OFFSET..CARD_SIZE_WORD_OFFSET + 2]
            .copy_from_slice(&0x1000u16.to_be_bytes());
        card[CARD_FAT_CHECKSUM_0_OFFSET] = 0xaa;
        card[CARD_FAT_CHECKSUM_1_OFFSET] = 0x55;
        card[CARD_USER_NAME_FLAG_OFFSET] = 1;
        card[CARD_USER_NAME_OFFSET..CARD_USER_NAME_OFFSET + 6].copy_from_slice(b"PLAYER");
        card[CARD_REGION_OFFSET] = 2;

        // Fill all 16 entries as free first.
        for i in 0..CARD_DIRECTORY_ENTRIES {
            card[CARD_DIRECTORY_OFFSET + i * CARD_DIRECTORY_ENTRY_LEN] = 0xff;
        }
        // Populate 3 saves across 2 NGH numbers (unsorted order).
        card[CARD_DIRECTORY_OFFSET..CARD_DIRECTORY_OFFSET + 4]
            .copy_from_slice(&[0x00, 0x02, 0x42, 0x04]);
        card[CARD_DIRECTORY_OFFSET + 4..CARD_DIRECTORY_OFFSET + 8]
            .copy_from_slice(&[0x01, 0x00, 0x55, 0x06]);
        card[CARD_DIRECTORY_OFFSET + 8..CARD_DIRECTORY_OFFSET + 12]
            .copy_from_slice(&[0x02, 0x02, 0x42, 0x09]);

        let view = parse_card_format(&card);
        assert_eq!(view.size_word, 0x1000);
        assert_eq!(view.fat_checksums, [0xaa, 0x55]);
        assert_eq!(view.user_name_flag, 1);
        assert_eq!(view.user_name, "PLAYER");
        assert_eq!(view.region, 2);
        assert_eq!(view.free_entries, 13);
        assert_eq!(view.saves_by_ngh.len(), 2);
        assert_eq!(view.saves_by_ngh[0].ngh, 0x0055);
        assert_eq!(view.saves_by_ngh[0].saves.len(), 1);
        assert_eq!(view.saves_by_ngh[1].ngh, 0x0242);
        assert_eq!(view.saves_by_ngh[1].saves.len(), 2);
        assert_eq!(view.saves_by_ngh[1].saves[1].first_block, 9);
    }
}
