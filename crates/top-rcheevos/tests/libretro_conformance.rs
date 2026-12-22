// SPDX-License-Identifier: MPL-2.0
//! Conformance tests feeding `top-libretro`-matching `retro_memory_descriptor`
//! layouts into vendored `rcheevos` (`rc_libretro_memory_init` /
//! `rc_libretro_memory_read`) per ADR-0006 §1.5 P9, ADR-0022 §4, and settled
//! unknowns U-0082, U-0083, and U-0084.

use top_rcheevos::console::ids::{
    ARCADE, GAME_GEAR, MASTER_SYSTEM, MEGA_DRIVE, NEO_GEO_CD, SEGA_32X, SEGA_CD, SG1000,
};
use top_rcheevos::libretro::{LibretroMemoryRegions, MemoryDescriptor, is_system_allowed};

const RETRO_MEMDESC_CONST: u64 = 1 << 0;
const RETRO_MEMDESC_BIGENDIAN: u64 = 1 << 1;
const RETRO_MEMDESC_SYSTEM_RAM: u64 = 1 << 2;
const RETRO_MEMDESC_SAVE_RAM: u64 = 1 << 3;

fn asymmetric_pattern(len: usize, mul: usize, add: usize) -> Vec<u8> {
    (0..len)
        .map(|i| {
            #[allow(clippy::cast_possible_truncation)]
            let byte = (i.wrapping_mul(mul).wrapping_add(add) ^ (i >> 8).wrapping_mul(13)) as u8;
            byte
        })
        .collect()
}

fn word_swapped(src: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; src.len()];
    let pairs = src.len() & !1;
    let mut i = 0;
    while i < pairs {
        dst[i] = src[i + 1];
        dst[i + 1] = src[i];
        i += 2;
    }
    if pairs < src.len() {
        dst[pairs] = src[pairs];
    }
    dst
}

fn read_byte(regions: &LibretroMemoryRegions<'_>, addr: u32) -> u8 {
    let mut out = [0u8; 1];
    assert_eq!(
        regions.read(addr, &mut out),
        1,
        "expected 1 byte at {addr:#08x}"
    );
    out[0]
}

fn read_slice(regions: &LibretroMemoryRegions<'_>, addr: u32, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let expected = u32::try_from(len).expect("slice length fits in u32");
    assert_eq!(
        regions.read(addr, &mut out),
        expected,
        "expected {len} bytes at {addr:#08x}"
    );
    out
}

#[test]
fn mega_drive_word_swapped_wram_and_linear_sram() {
    let guest_wram = asymmetric_pattern(0x1_0000, 37, 0x11);
    let mirror_wram = word_swapped(&guest_wram);
    let sram = asymmetric_pattern(0x1_0000, 53, 0x5a);

    // Exact descriptors published by `top-libretro/src/ffi/memory.rs`.
    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &mirror_wram,
            offset: 0,
            start: 0x00ff_0000,
            select: 0,
            disconnect: 0,
            len: mirror_wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &sram,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len: sram.len(),
            addrspace: Some("SRAM"),
        },
    ];
    let regions = LibretroMemoryRegions::from_memory_map(MEGA_DRIVE, &descs)
        .expect("MD memory map must initialize");
    assert_eq!(regions.total_size(), 0x02_0000);

    // U-0082: 68000 Work RAM reads `guest_wram[addr ^ 1]`.
    for addr in [0u32, 1, 2, 3, 0x0123, 0x7ffe, 0x7fff, 0xfffe, 0xffff] {
        assert_eq!(read_byte(&regions, addr), guest_wram[(addr ^ 1) as usize]);
    }
    // U-0082: Cartridge SRAM is linear / unswapped, and `start: 0` does not collide.
    for addr in [0u32, 1, 2, 3, 0x0456, 0xfffe, 0xffff] {
        assert_eq!(read_byte(&regions, 0x01_0000 + addr), sram[addr as usize]);
    }
    // Cross-region boundary read across Work RAM ($00FFFE..=$00FFFF) -> SRAM ($010000..=$010001).
    let boundary = read_slice(&regions, 0x00_fffe, 4);
    assert_eq!(
        boundary,
        vec![guest_wram[0xffff], guest_wram[0xfffe], sram[0], sram[1]]
    );
    // Past end of RA space.
    let mut past = [0u8; 4];
    assert_eq!(regions.read(0x02_0000, &mut past), 0);

    // Confirm `rc_libretro` ignores RETRO_MEMDESC_BIGENDIAN (proving U-0082 swap is mandatory).
    let raw_descs = [MemoryDescriptor {
        flags: RETRO_MEMDESC_SYSTEM_RAM | RETRO_MEMDESC_BIGENDIAN,
        data: &guest_wram,
        offset: 0,
        start: 0x00ff_0000,
        select: 0,
        disconnect: 0,
        len: guest_wram.len(),
        addrspace: None,
    }];
    let raw_regions = LibretroMemoryRegions::from_memory_map(MEGA_DRIVE, &raw_descs)
        .expect("raw MD map must initialize");
    assert_eq!(read_byte(&raw_regions, 0), guest_wram[0]);
    assert_ne!(guest_wram[0], guest_wram[1]);
}

#[test]
fn sega_cd_and_32x_cd_swapped_regions_and_128k_word_ram_modes() {
    let guest_wram = asymmetric_pattern(0x1_0000, 17, 0x03);
    let guest_prg = asymmetric_pattern(0x8_0000, 29, 0x41);
    let guest_word_2m = asymmetric_pattern(0x4_0000, 43, 0x77);
    let guest_word_bank0 = asymmetric_pattern(0x2_0000, 61, 0x19);
    let guest_word_bank1 = asymmetric_pattern(0x2_0000, 67, 0x8d);

    let mirror_wram = word_swapped(&guest_wram);
    let mirror_prg = word_swapped(&guest_prg);
    let mirror_word_2m = word_swapped(&guest_word_2m);
    let mirror_bank0 = word_swapped(&guest_word_bank0);
    let mirror_bank1 = word_swapped(&guest_word_bank1);

    // U-0084: 32X CD uses RC_CONSOLE_SEGA_CD (9) and the same 3-region map.
    // Even if a core publishes a 256 KiB Word RAM descriptor, rcheevos truncates to 128 KiB (U-0083).
    let descs_2m = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &mirror_wram,
            offset: 0,
            start: 0x00ff_0000,
            select: 0,
            disconnect: 0,
            len: mirror_wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &mirror_prg,
            offset: 0,
            start: 0x8002_0000,
            select: 0,
            disconnect: 0,
            len: mirror_prg.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &mirror_word_2m,
            offset: 0,
            start: 0x0020_0000,
            select: 0,
            disconnect: 0,
            len: mirror_word_2m.len(),
            addrspace: None,
        },
    ];
    let regions_2m = LibretroMemoryRegions::from_memory_map(SEGA_CD, &descs_2m)
        .expect("Sega CD 2M map must initialize");
    assert_eq!(regions_2m.total_size(), 0x0b_0000);

    // Cross-region boundaries: 68K RAM -> PRG RAM, PRG RAM -> Word RAM.
    assert_eq!(
        read_slice(&regions_2m, 0x00_fffe, 4),
        vec![
            guest_wram[0xffff],
            guest_wram[0xfffe],
            guest_prg[1],
            guest_prg[0]
        ]
    );
    assert_eq!(
        read_slice(&regions_2m, 0x08_fffe, 4),
        vec![
            guest_prg[0x7_ffff],
            guest_prg[0x7_fffe],
            guest_word_2m[1],
            guest_word_2m[0]
        ]
    );
    assert_eq!(
        read_slice(&regions_2m, 0x0a_fffe, 2),
        vec![guest_word_2m[0x1_ffff], guest_word_2m[0x1_fffe]]
    );
    let mut past = [0u8; 4];
    assert_eq!(regions_2m.read(0x0b_0000, &mut past), 0);

    // U-0083: 1M mode switches expose the live Main-CPU $200000..$21FFFF bank.
    for (bank_guest, bank_mirror) in [
        (&guest_word_bank0, &mirror_bank0),
        (&guest_word_bank1, &mirror_bank1),
    ] {
        let descs_1m = [
            descs_2m[0].clone_desc(),
            descs_2m[1].clone_desc(),
            MemoryDescriptor {
                flags: RETRO_MEMDESC_SYSTEM_RAM,
                data: bank_mirror,
                offset: 0,
                start: 0x0020_0000,
                select: 0,
                disconnect: 0,
                len: bank_mirror.len(),
                addrspace: None,
            },
        ];
        let regions_1m = LibretroMemoryRegions::from_memory_map(SEGA_CD, &descs_1m)
            .expect("Sega CD 1M map must initialize");
        assert_eq!(regions_1m.total_size(), 0x0b_0000);
        for offset in [0u32, 1, 0x1234, 0x1_fffe, 0x1_ffff] {
            assert_eq!(
                read_byte(&regions_1m, 0x09_0000 + offset),
                bank_guest[(offset ^ 1) as usize]
            );
        }
    }
}

trait CloneDesc<'a> {
    fn clone_desc(&self) -> MemoryDescriptor<'a>;
}

impl<'a> CloneDesc<'a> for MemoryDescriptor<'a> {
    fn clone_desc(&self) -> MemoryDescriptor<'a> {
        MemoryDescriptor {
            flags: self.flags,
            data: self.data,
            offset: self.offset,
            start: self.start,
            select: self.select,
            disconnect: self.disconnect,
            len: self.len,
            addrspace: self.addrspace,
        }
    }
}

#[test]
fn sega_32x_full_and_top_libretro_maps() {
    let guest_wram = asymmetric_pattern(0x1_0000, 19, 0x22);
    let mirror_wram = word_swapped(&guest_wram);
    let sdram = asymmetric_pattern(0x4_0000, 41, 0x33);
    let save_ram = asymmetric_pattern(0x1_0000, 47, 0x44);

    let full_descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &mirror_wram,
            offset: 0,
            start: 0x00ff_0000,
            select: 0,
            disconnect: 0,
            len: mirror_wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM | RETRO_MEMDESC_BIGENDIAN | RETRO_MEMDESC_CONST,
            data: &sdram,
            offset: 0,
            start: 0x0600_0000,
            select: 0,
            disconnect: 0,
            len: sdram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &save_ram,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len: save_ram.len(),
            addrspace: Some("SRAM"),
        },
    ];
    let regions = LibretroMemoryRegions::from_memory_map(SEGA_32X, &full_descs)
        .expect("32X memory map must initialize");
    assert_eq!(regions.total_size(), 0x06_0000);
    assert_eq!(
        read_slice(&regions, 0x00_fffe, 4),
        vec![guest_wram[0xffff], guest_wram[0xfffe], sdram[0], sdram[1]]
    );
    assert_eq!(
        read_slice(&regions, 0x04_fffe, 4),
        vec![sdram[0x3_fffe], sdram[0x3_ffff], save_ram[0], save_ram[1]]
    );

    // Current `top-libretro` export (SH-2 SDRAM + Cart SRAM; MD 68K RAM pending `top-session`).
    let partial = &full_descs[1..];
    let partial_regions = LibretroMemoryRegions::from_memory_map(SEGA_32X, partial)
        .expect("partial 32X memory map must initialize");
    assert_eq!(partial_regions.total_size(), 0x06_0000);
    assert!(partial_regions.find(0x00_0000).is_none());
    assert_eq!(read_byte(&partial_regions, 0x01_0000), sdram[0]);
    assert_eq!(read_byte(&partial_regions, 0x05_0000), save_ram[0]);
}

#[test]
fn sms_pbc_and_game_gear_linear_maps_and_sram_real_address() {
    let wram = asymmetric_pattern(0x2000, 23, 0x05);
    let sram = asymmetric_pattern(0x8000, 31, 0x67);

    // Exact descriptors published by `top-libretro/src/ffi/memory.rs` for SMS/GG/PBC.
    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &wram,
            offset: 0,
            start: 0xc000,
            select: 0xc000,
            disconnect: 0x2000,
            len: wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &sram,
            offset: 0,
            start: 0x01_0000,
            select: 0,
            disconnect: 0,
            len: sram.len(),
            addrspace: Some("SRAM"),
        },
    ];
    for console_id in [MASTER_SYSTEM, GAME_GEAR] {
        let regions = LibretroMemoryRegions::from_memory_map(console_id, &descs)
            .expect("SMS/GG map must initialize");
        assert_eq!(regions.total_size(), 0x00_a000);
        assert_eq!(read_slice(&regions, 0x00_0000, 4), wram[..4]);
        assert_eq!(
            read_slice(&regions, 0x00_1ffe, 4),
            vec![wram[0x1ffe], wram[0x1fff], sram[0], sram[1]]
        );
        assert_eq!(read_slice(&regions, 0x00_9ffc, 4), sram[0x7ffc..0x8000]);
    }

    // Regression check: `start: 0` fails to map SMS/GG Cartridge RAM ($010000).
    let wrong_sram = [
        descs[0].clone_desc(),
        MemoryDescriptor {
            start: 0,
            ..descs[1].clone_desc()
        },
    ];
    let wrong = LibretroMemoryRegions::from_memory_map(MASTER_SYSTEM, &wrong_sram)
        .expect("SMS map with WRAM still initializes");
    assert!(wrong.find(0x00_2000).is_none());
}

#[test]
fn sg1000_linear_ram_mirror_and_ext_ram() {
    let wram = asymmetric_pattern(0x0400, 13, 0x09);
    let ext_8000 = asymmetric_pattern(0x2000, 71, 0xaa);

    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &wram,
            offset: 0,
            start: 0xc000,
            select: 0xc000,
            disconnect: 0x3c00,
            len: wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &ext_8000,
            offset: 0,
            start: 0x8000,
            select: 0xe000,
            disconnect: 0,
            len: ext_8000.len(),
            addrspace: None,
        },
    ];
    let regions =
        LibretroMemoryRegions::from_memory_map(SG1000, &descs).expect("SG-1000 map must init");
    assert_eq!(regions.total_size(), 0x00_6000);
    assert_eq!(read_slice(&regions, 0x00_0000, 4), wram[..4]);
    // 1 KiB System RAM mirrors into $C400 (RA $000400) via disconnect = 0x3C00.
    assert_eq!(read_slice(&regions, 0x00_0400, 4), wram[..4]);
    // Unmapped $2000 expansion region (RA $002000..=$003FFF).
    assert!(regions.find(0x00_2000).is_none());
    // $8000 expansion RAM (RA $004000..=$005FFF).
    assert_eq!(read_slice(&regions, 0x00_4000, 4), ext_8000[..4]);
    assert_eq!(read_slice(&regions, 0x00_5ffc, 4), ext_8000[0x1ffc..0x2000]);
}

#[test]
fn ngcd_work_ram_and_card_non_collision() {
    // Byte order stays linear big-endian pending E10.1-2 verification (ADR-0022 §4).
    let wram = asymmetric_pattern(0x1_0000, 41, 0x2b);
    let card = asymmetric_pattern(0x2000, 17, 0x88);

    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM | RETRO_MEMDESC_BIGENDIAN | RETRO_MEMDESC_CONST,
            data: &wram,
            offset: 0,
            start: 0x10_0000,
            select: 0,
            disconnect: 0,
            len: wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &card,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len: card.len(),
            addrspace: Some("SRAM"),
        },
    ];
    let regions =
        LibretroMemoryRegions::from_memory_map(NEO_GEO_CD, &descs).expect("NGCD map must init");
    assert_eq!(regions.total_size(), 0x01_0000);
    // System RAM ($000000..=$00F2FF) and Reserved RAM ($00F300..=$00FFFF).
    assert_eq!(read_slice(&regions, 0x00_0000, 4), wram[..4]);
    assert_eq!(read_slice(&regions, 0x00_f2fe, 4), wram[0xf2fe..0xf302]);
    assert_eq!(read_slice(&regions, 0x00_fffc, 4), wram[0xfffc..0x1_0000]);
}

#[test]
fn neogeo_work_ram_card_and_backup_descriptors() {
    // Exact descriptors published by `top-libretro/src/ffi/memory.rs` for Neo Geo AES/MVS.
    // `rcheevos` v12.5.0 defines no memory region table for `RC_CONSOLE_ARCADE` (27),
    // so `from_memory_map` returns `None` until published arcade Neo Geo mappings are
    // confirmed (crates/top-rcheevos/tests/neogeo.rs, top-session/src/neogeo/achievements.rs).
    let wram = asymmetric_pattern(0x1_0000, 43, 0x17);
    let card = asymmetric_pattern(0x0800, 19, 0x55);
    let backup = asymmetric_pattern(0x1_0000, 29, 0x99);

    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM | RETRO_MEMDESC_BIGENDIAN | RETRO_MEMDESC_CONST,
            data: &wram,
            offset: 0,
            start: 0x10_0000,
            select: 0,
            disconnect: 0,
            len: wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &card,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len: card.len(),
            addrspace: Some("SRAM"),
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM | RETRO_MEMDESC_CONST,
            data: &backup,
            offset: 0,
            start: 0xd0_0000,
            select: 0,
            disconnect: 0,
            len: backup.len(),
            addrspace: Some("BACKUP"),
        },
    ];
    assert!(LibretroMemoryRegions::from_memory_map(ARCADE, &descs).is_none());
}

#[test]
fn rcheevos_denylist_treats_empty_core_name_as_allowed() {
    // ADR-0006 §1.6 / Q19: never rely on `rc_libretro_is_system_allowed` alone.
    assert_eq!(is_system_allowed("", MEGA_DRIVE), Ok(true));
    assert_eq!(
        is_system_allowed("UnknownTopEmuTestCore", MEGA_DRIVE),
        Ok(true)
    );
}

#[test]
fn blocks_iterator_preserves_mapped_slices_and_null_fillers() {
    let wram = asymmetric_pattern(0x8000, 17, 0x21);
    let sram = asymmetric_pattern(0x4000, 23, 0x42);
    let descs = [
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            data: &wram,
            offset: 0,
            start: 0x00ff_0000,
            select: 0,
            disconnect: 0,
            len: wram.len(),
            addrspace: None,
        },
        MemoryDescriptor {
            flags: RETRO_MEMDESC_SAVE_RAM,
            data: &sram,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len: sram.len(),
            addrspace: Some("SRAM"),
        },
    ];
    let regions = LibretroMemoryRegions::from_memory_map(MEGA_DRIVE, &descs)
        .expect("MD partial memory map must initialize");
    let blocks: Vec<(usize, Option<&[u8]>)> = regions.blocks().collect();
    let total: usize = blocks.iter().map(|(size, _)| *size).sum();
    assert_eq!(total, regions.total_size());
    assert_eq!(regions.total_size(), 0x02_0000);
    assert_eq!(
        blocks.first().copied(),
        Some((0x8000, Some(wram.as_slice())))
    );
    assert!(
        blocks
            .iter()
            .any(|(size, data)| *size == 0x8000 && data.is_none())
    );
    assert!(
        blocks
            .iter()
            .any(|(size, data)| *size == 0x4000 && *data == Some(sram.as_slice()))
    );
}
