// SPDX-License-Identifier: MPL-2.0
//! P-9. Synthetic Macintosh low-memory, trap table and heap-zone views.

use super::*;
use top_host_api::{
    PIPPIN_MAC_MAX_FREE_MP_WALK, PippinMac, PippinMacBlockKind, PippinMacChainStop,
    PippinMacExpandMem, PippinMacHeapFormat, PippinMacTrapKind, PippinMacZoneStop,
};

fn store_u16(words: &mut Vec<u32>, address: u32, value: u16) {
    words.extend([
        0x3fc0_0000 | (address >> 16),
        0x63de_0000 | (address & 0xffff),
        0x3be0_0000,
        0x63ff_0000 | u32::from(value),
        0xb3fe_0000, // sth r31,0(r30)
    ]);
}

fn store_i16(words: &mut Vec<u32>, address: u32, value: i16) {
    store_u16(words, address, u16::from_be_bytes(value.to_be_bytes()));
}

fn store_u8(words: &mut Vec<u32>, address: u32, value: u8) {
    words.extend([
        0x3fc0_0000 | (address >> 16),
        0x63de_0000 | (address & 0xffff),
        0x3be0_0000 | u32::from(value),
        0x9bfe_0000, // stb r31,0(r30)
    ]);
}

fn store_bytes(words: &mut Vec<u32>, address: u32, bytes: &[u8]) {
    for (i, &byte) in bytes.iter().enumerate() {
        store_u8(words, address + u32::try_from(i).unwrap(), byte);
    }
}

fn zero_words(words: &mut Vec<u32>, base: u32, count: u16) {
    words.extend([
        0x3fc0_0000 | (base >> 16),
        0x63de_0000 | (base & 0xffff),
        0x3be0_0000,
        0x3860_0000,
        0x6063_0000 | u32::from(count),
        0x7c69_03a6, // mtctr r3
        0x93fe_0000, // stw r31,0(r30)
        0x3bde_0004, // addi r30,r30,4
        0x4200_fff8, // bdnz -8
    ]);
}

fn mtspr_imm(words: &mut Vec<u32>, spr: u32, value: u32) {
    let encoded = ((spr & 0x1f) << 5) | ((spr >> 5) & 0x1f);
    words.extend([
        0x3fe0_0000 | (value >> 16),
        0x63ff_0000 | (value & 0xffff),
        0x7fe0_03a6 | (encoded << 11),
    ]);
}

fn mtmsr_imm(words: &mut Vec<u32>, value: u16) {
    words.extend([
        0x3860_0000,
        0x6063_0000 | u32::from(value),
        0x7c60_0124, // mtmsr r3
    ]);
}

fn next_pc(words: &[u32]) -> u32 {
    RESET + 4 * u32::try_from(words.len()).unwrap()
}

fn write_zone_header(
    words: &mut Vec<u32>,
    base: u32,
    bk_lim: u32,
    h_fst_free: u32,
    zcb_free: u32,
    heap_type: u8,
) {
    store(words, base, bk_lim);
    store(words, base + 0x04, base + 0x34); // purgePtr
    store(words, base + 0x08, h_fst_free);
    store(words, base + 0x0c, zcb_free);
    store(words, base + 0x10, 0xffc0_2200); // gzProc
    store_u16(words, base + 0x14, 64); // moreMast
    store_u16(words, base + 0x16, 0x0002); // flags
    store_u8(words, base + 0x1e, heap_type);
    store(words, base + 0x30, base + 0x34); // allocPtr
}

fn write_block_32(
    words: &mut Vec<u32>,
    address: u32,
    tag_byte: u8,
    flags: u8,
    size_correction: u8,
    physical_size: u32,
    tag_word: u32,
) {
    let header =
        (u32::from(tag_byte) << 24) | (u32::from(flags) << 16) | u32::from(size_correction);
    store(words, address, header);
    store(words, address + 4, physical_size);
    store(words, address + 8, tag_word);
}

fn write_block_24(
    words: &mut Vec<u32>,
    address: u32,
    tag_byte: u8,
    physical_size: u32,
    tag_word: u32,
) {
    let header = (u32::from(tag_byte) << 24) | (physical_size & 0x00ff_ffff);
    store(words, address, header);
    store(words, address + 4, tag_word);
}

fn run_to_end(words: Vec<u32>) -> PippinSession {
    let done = next_pc(&words);
    let mut session = boot(words);
    let id = session.set_rule(at(done)).unwrap();
    stop(&mut session);
    session.clear_rule(id).unwrap();
    session
}

fn populate_synthetic_mac() -> Vec<u32> {
    let mut words = Vec::new();
    zero_words(&mut words, 0, 0x1000); // 16 KiB at 0x0000..0x4000

    store(&mut words, 0x0028, 0xffc0_4000);
    store(&mut words, 0x002c, 0xffc0_4100);
    mtspr_imm(&mut words, 272, 0x68ff_e000);
    mtspr_imm(&mut words, 273, 0x0000_2000);
    mtspr_imm(&mut words, 274, 0xdead_beef);
    mtspr_imm(&mut words, 275, 0x1234_5678);

    store(&mut words, 0x0108, 0x0050_0000); // MemTop
    store(&mut words, 0x010c, 0x004f_e000); // BufPtr
    store(&mut words, 0x0114, 0x0008_0000); // HeapEnd
    store(&mut words, 0x0118, 0x0000_3000); // TheZone (same as ApplZone)
    store_u8(&mut words, 0x012f, 4); // CPUFlag (68LC040)
    store(&mut words, 0x0130, 0x0040_0000); // ApplLimit
    store(&mut words, 0x016a, 0x0001_2345); // Ticks
    store(&mut words, 0x020c, 0xac12_3456); // Time
    store_i16(&mut words, 0x0210, -1); // BootDrive
    store_i16(&mut words, 0x0220, -108); // MemErr
    store_u16(&mut words, 0x028e, 0x3fff); // ROM85
    store(&mut words, 0x02a6, 0x0000_2000); // SysZone
    store(&mut words, 0x02aa, 0x0000_3000); // ApplZone
    store(&mut words, 0x02ae, 0xffc0_0000); // ROMBase
    store(&mut words, 0x02b2, 0x0001_0000); // RAMBase
    store(&mut words, 0x02b6, 0x0000_2800); // ExpandMem
    store_i16(&mut words, 0x0900, 12); // CurApRefNum
    store(&mut words, 0x0904, 0x004f_c000); // CurrentA5
    store(&mut words, 0x0908, 0x004f_8000); // CurStackBase
    store_bytes(&mut words, 0x0910, b"\x06Pippin"); // CurApName
    store_i16(&mut words, 0x0af0, 25); // DSErrCode (SysErr)
    store_u8(&mut words, 0x0cb2, 1); // MMU32Bit

    store_u16(&mut words, 0x2800, 0x011a);
    store(&mut words, 0x2802, 0x0000_0240);

    // Trap dispatch tables: _Unimplemented ($A89F) at 0x107C.
    store(&mut words, 0x107c, 0xffc0_9999);
    store(&mut words, 0x0400, 0xffc0_1000); // OS $A000 in ROM
    store(&mut words, 0x0404, 0xffc0_9999); // OS $A001 unimplemented
    store(&mut words, 0x0478, 0x0001_4200); // OS $A01E patched in RAM
    store(&mut words, 0x0e00, 0xffc1_0000); // Toolbox $A800 in ROM
    store(&mut words, 0x15d0, 0x0002_0000); // Toolbox $A9F4 patched in RAM

    // 32-bit SysZone at 0x2000: 3 blocks (0x30 non-rel + 0x20 rel + 0x40 free).
    write_zone_header(&mut words, 0x2000, 0x20c4, 0x2040, 0x40, 0x01);
    write_block_32(&mut words, 0x2034, 0x40, 0x00, 2, 0x30, 0x2000);
    store(&mut words, 0x2040, 0x2044); // free MP 0 -> MP 1
    store(&mut words, 0x2044, 0); // free MP 1 -> nil
    write_block_32(&mut words, 0x2064, 0x80, 0xa0, 4, 0x20, 0x0040);
    write_block_32(&mut words, 0x2084, 0x00, 0x00, 0, 0x40, 0);

    // 24-bit ApplZone at 0x3000: 2 blocks (0x18 rel + 0x10 free).
    write_zone_header(&mut words, 0x3000, 0x305c, 0, 0x10, 0x00);
    write_block_24(&mut words, 0x3034, 0x83, 0x18, 0x0050);
    write_block_24(&mut words, 0x304c, 0x00, 0x10, 0);
    words
}

fn assert_synthetic_traps(session: &PippinSession, view: &PippinMac) {
    let ext = session.pippin_ext().unwrap();
    let traps = view.traps.unwrap();
    assert_eq!(traps.os_table_base, 0x0400);
    assert_eq!(traps.os_table_entries, 256);
    assert_eq!(traps.os_implemented, 2);
    assert_eq!(traps.tool_table_base, 0x0e00);
    assert_eq!(traps.tool_table_entries, 1024);
    assert_eq!(traps.toolbox_implemented, 2);
    assert_eq!(traps.unimplemented_trap, 0xffc0_9999);

    let os_in_rom = ext.pippin_mac_trap(0xa000).unwrap();
    assert_eq!(os_in_rom.kind, PippinMacTrapKind::Os);
    assert_eq!((os_in_rom.index, os_in_rom.table_address), (0, 0x0400));
    assert_eq!(os_in_rom.target, 0xffc0_1000);
    assert!(!os_in_rom.unimplemented && os_in_rom.in_rom);

    let os_patched = ext.pippin_mac_trap(0xa71e).unwrap(); // OS trap ignores bits 10..8
    assert_eq!(os_patched.kind, PippinMacTrapKind::Os);
    assert_eq!((os_patched.index, os_patched.table_address), (0x1e, 0x0478));
    assert_eq!(os_patched.target, 0x0001_4200);
    assert!(!os_patched.unimplemented && !os_patched.in_rom);

    assert!(ext.pippin_mac_trap(0xa001).unwrap().unimplemented);

    let tool_in_rom = ext.pippin_mac_trap(0xa800).unwrap();
    assert_eq!(tool_in_rom.kind, PippinMacTrapKind::Toolbox);
    assert_eq!(tool_in_rom.target, 0xffc1_0000);
    assert!(!tool_in_rom.unimplemented && tool_in_rom.in_rom);

    let tool_patched = ext.pippin_mac_trap(0xa9f4).unwrap();
    assert_eq!(tool_patched.kind, PippinMacTrapKind::Toolbox);
    assert_eq!(
        (tool_patched.index, tool_patched.table_address),
        (0x1f4, 0x15d0)
    );
    assert!(!tool_patched.unimplemented && !tool_patched.in_rom);

    let tool_zero = ext.pippin_mac_trap(0xa801).unwrap();
    assert_eq!(tool_zero.target, 0);
    assert!(tool_zero.unimplemented && !tool_zero.in_rom);

    assert_eq!(ext.pippin_mac_trap(0x4e75), Err(DebugError::InvalidTarget));
    assert_eq!(ext.pippin_mac_trap(0xf000), Err(DebugError::InvalidTarget));
}

fn assert_synthetic_zones(view: &PippinMac) {
    // TheZone == ApplZone, so zones is deduplicated to [SysZone, ApplZone].
    assert_eq!(view.zones.len(), 2);

    let sys = &view.zones[0];
    assert_eq!(sys.address, 0x2000);
    assert_eq!(sys.format, Some(PippinMacHeapFormat::Bit32));
    assert_eq!(sys.stop, PippinMacZoneStop::Complete);
    assert_eq!(sys.header.unwrap().more_mast, 64);
    assert_eq!(sys.blocks.len(), 3);
    assert_eq!(sys.blocks[0].kind, PippinMacBlockKind::NonRelocatable);
    assert_eq!(
        (
            sys.blocks[0].address,
            sys.blocks[0].data_address,
            sys.blocks[0].physical_size,
            sys.blocks[0].logical_size,
            sys.blocks[0].size_correction,
            sys.blocks[0].tag_word,
        ),
        (0x2034, 0x2040, 0x30, 34, 2, 0x2000)
    );
    assert_eq!(sys.blocks[1].kind, PippinMacBlockKind::Relocatable);
    assert_eq!(
        (
            sys.blocks[1].flags,
            sys.blocks[1].logical_size,
            sys.blocks[1].tag_word
        ),
        (0xa0, 16, 0x0040)
    );
    assert_eq!(sys.blocks[2].kind, PippinMacBlockKind::Free);
    assert_eq!(sys.blocks[2].logical_size, 52);
    assert_eq!((sys.allocated_bytes, sys.free_bytes), (0x50, 0x40));
    let mp = sys.free_master_pointers.unwrap();
    assert_eq!(
        (mp.head, mp.count, mp.stop),
        (0x2040, 2, PippinMacChainStop::Complete)
    );

    let appl = &view.zones[1];
    assert_eq!(appl.address, 0x3000);
    assert_eq!(appl.format, Some(PippinMacHeapFormat::Bit24));
    assert_eq!(appl.stop, PippinMacZoneStop::Complete);
    assert_eq!(appl.blocks.len(), 2);
    assert_eq!(appl.blocks[0].kind, PippinMacBlockKind::Relocatable);
    assert_eq!(
        (
            appl.blocks[0].data_address,
            appl.blocks[0].logical_size,
            appl.blocks[0].size_correction,
            appl.blocks[0].tag_word,
        ),
        (0x303c, 13, 3, 0x0050)
    );
    assert_eq!((appl.allocated_bytes, appl.free_bytes), (0x18, 0x10));
    assert_eq!(
        appl.free_master_pointers.unwrap().stop,
        PippinMacChainStop::Complete
    );
}

#[test]
fn pippin_mac_decodes_low_memory_traps_emulator_context_and_zones_passively() {
    let mut session = run_to_end(populate_synthetic_mac());
    let hash = session.state_hash().unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let view = session.pippin_ext().unwrap().pippin_mac();

    assert_eq!(view.cut, session.cut());
    let low = view.low_memory.unwrap();
    assert_eq!(low.mem_top, 0x0050_0000);
    assert_eq!(low.buf_ptr, 0x004f_e000);
    assert_eq!(low.heap_end, 0x0008_0000);
    assert_eq!(low.the_zone, 0x3000);
    assert_eq!(low.cpu_flag, 4);
    assert_eq!(low.appl_limit, 0x0040_0000);
    assert_eq!(low.ticks, 0x0001_2345);
    assert_eq!(low.time, 0xac12_3456);
    assert_eq!(low.boot_drive, -1);
    assert_eq!(low.mem_err, -108);
    assert_eq!(low.rom85, 0x3fff);
    assert_eq!(low.sys_zone, 0x2000);
    assert_eq!(low.appl_zone, 0x3000);
    assert_eq!(low.rom_base, 0xffc0_0000);
    assert_eq!(low.ram_base, 0x0001_0000);
    assert_eq!(low.expand_mem, 0x2800);
    assert_eq!(low.cur_ap_ref_num, 12);
    assert_eq!(low.current_a5, 0x004f_c000);
    assert_eq!(low.cur_stack_base, 0x004f_8000);
    assert_eq!(low.cur_ap_name.as_bytes(), b"Pippin");
    assert!(!low.cur_ap_name.truncated());
    assert_eq!(low.sys_err, 25);
    assert_eq!(low.mmu_32bit, 1);

    assert_eq!(view.emulator.a_line_vector, Some(0xffc0_4000));
    assert_eq!(view.emulator.f_line_vector, Some(0xffc0_4100));
    assert_eq!(
        view.emulator.expand_mem,
        Some(PippinMacExpandMem {
            address: 0x2800,
            version: 0x011a,
            size: 0x0240,
        })
    );
    assert_eq!(
        view.emulator.sprg,
        [0x68ff_e000, 0x0000_2000, 0xdead_beef, 0x1234_5678]
    );

    assert_synthetic_traps(&session, &view);
    assert_synthetic_zones(&view);

    assert_eq!(session.system().machine().board().memory().unanswered, 0);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), saved);
}

#[test]
fn pippin_mac_handles_uninitialized_ram_overlong_names_and_bad_addresses() {
    // Fresh power-on patterned RAM must never panic or perturb machine state.
    let mut fresh = boot(vec![]);
    let fresh_hash = fresh.state_hash().unwrap();
    let fresh_view = fresh.pippin_ext().unwrap().pippin_mac();
    assert!(fresh_view.low_memory.is_some());
    assert!(fresh_view.zones.len() <= 3);
    assert_eq!(fresh.state_hash().unwrap(), fresh_hash);

    // Zeroed low memory + overlong CurApName length byte.
    let mut words = Vec::new();
    zero_words(&mut words, 0, 0x0900);
    store_u8(&mut words, 0x0910, 200);
    store_bytes(&mut words, 0x0911, b"ABCDEFGHIJKLMNOPQRSTUVWXYZ01234");
    let mut session = run_to_end(words);
    let hash = session.state_hash().unwrap();
    let ext = session.pippin_ext().unwrap();
    let view = ext.pippin_mac();

    let low = view.low_memory.unwrap();
    assert_eq!(low.cur_ap_name.raw_len, 200);
    assert_eq!(low.cur_ap_name.len, 31);
    assert!(low.cur_ap_name.truncated());
    assert_eq!(
        low.cur_ap_name.as_bytes(),
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZ01234"
    );
    assert!(view.emulator.expand_mem.is_none());
    let traps = view.traps.unwrap();
    assert_eq!(
        (
            traps.unimplemented_trap,
            traps.os_implemented,
            traps.toolbox_implemented
        ),
        (0, 0, 0)
    );
    assert!(view.zones.is_empty());

    assert_eq!(
        ext.pippin_mac_zone(0, 64).stop,
        PippinMacZoneStop::InvalidAddress
    );
    assert_eq!(
        ext.pippin_mac_zone(0x2001, 64).stop,
        PippinMacZoneStop::InvalidAddress
    );
    let zero_zone = ext.pippin_mac_zone(0x2000, 64);
    assert!(zero_zone.header.is_some());
    assert_eq!(zero_zone.stop, PippinMacZoneStop::InvalidHeader);
    assert_eq!(
        ext.pippin_mac_zone(0xffff_ffe0, 64).stop,
        PippinMacZoneStop::InvalidHeader
    );
    assert_eq!(
        ext.pippin_mac_zone(0xf080_0000, 64).stop,
        PippinMacZoneStop::Unreadable
    );
    assert_eq!(session.system().machine().board().memory().unanswered, 0);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_mac_zone_bounds_corrupted_blocks_modern_heaps_and_truncation() {
    let mut words = Vec::new();
    zero_words(&mut words, 0x2000, 0x0400);

    // 0x2000: zero-sized block (would loop infinitely without strict progress).
    write_zone_header(&mut words, 0x2000, 0x2080, 0, 0, 0x01);
    write_block_32(&mut words, 0x2034, 0x00, 0, 0, 0, 0);

    // 0x2200: invalid tag 0b11 (0xC0).
    write_zone_header(&mut words, 0x2200, 0x2280, 0, 0, 0x01);
    write_block_32(&mut words, 0x2234, 0xc0, 0, 0, 0x20, 0);

    // 0x2400: size_correction exceeds payload (12 + 20 > 24).
    write_zone_header(&mut words, 0x2400, 0x2480, 0, 0, 0x01);
    write_block_32(&mut words, 0x2434, 0x40, 0, 20, 24, 0x2400);

    // 0x2600: valid block 0 followed by a block that overshoots bkLim.
    write_zone_header(&mut words, 0x2600, 0x2664, 0, 0, 0x01);
    write_block_32(&mut words, 0x2634, 0x40, 0, 0, 0x20, 0x2600);
    write_block_32(&mut words, 0x2654, 0x00, 0, 0, 0x40, 0);

    // 0x2800: odd physical block size.
    write_zone_header(&mut words, 0x2800, 0x2880, 0, 0, 0x01);
    write_block_32(&mut words, 0x2834, 0x00, 0, 0, 15, 0);

    // 0x2A00: Modern Memory Manager heap (kNewStyleHeap = 0x02).
    write_zone_header(&mut words, 0x2a00, 0x2b00, 0, 0x80, 0x02);

    // 0x2C00: Valid 32-bit zone with 5 blocks of 0x10 bytes each.
    write_zone_header(&mut words, 0x2c00, 0x2c34 + 5 * 0x10, 0, 0, 0x01);
    for i in 0..5_u32 {
        write_block_32(&mut words, 0x2c34 + i * 0x10, 0x40, 0, 0, 0x10, 0x2c00);
    }

    // 0x2E00: 24-bit zone with an invalid 8-byte block (< 12-byte minimum).
    write_zone_header(&mut words, 0x2e00, 0x2e3c, 0, 8, 0x00);
    write_block_24(&mut words, 0x2e34, 0x00, 8, 0);

    // 0x2F00: 24-bit zone with a valid minimum 12-byte free block.
    write_zone_header(&mut words, 0x2f00, 0x2f40, 0, 12, 0x00);
    write_block_24(&mut words, 0x2f34, 0x00, 12, 0);

    let mut session = run_to_end(words);
    let hash = session.state_hash().unwrap();
    let ext = session.pippin_ext().unwrap();

    for bad in [0x2000, 0x2200, 0x2400, 0x2800, 0x2e00] {
        let z = ext.pippin_mac_zone(bad, 32);
        assert_eq!(z.stop, PippinMacZoneStop::MalformedBlock, "zone {bad:#x}");
        assert!(z.blocks.is_empty());
    }

    let min_24 = ext.pippin_mac_zone(0x2f00, 32);
    assert_eq!(min_24.format, Some(PippinMacHeapFormat::Bit24));
    assert_eq!(min_24.stop, PippinMacZoneStop::Complete);
    assert_eq!(min_24.blocks.len(), 1);
    assert_eq!((min_24.free_bytes, min_24.blocks[0].logical_size), (12, 4));

    let overshoot = ext.pippin_mac_zone(0x2600, 32);
    assert_eq!(overshoot.stop, PippinMacZoneStop::MalformedBlock);
    assert_eq!(overshoot.blocks.len(), 1);
    assert_eq!(overshoot.allocated_bytes, 0x20);

    let modern = ext.pippin_mac_zone(0x2a00, 32);
    assert_eq!(modern.format, Some(PippinMacHeapFormat::Modern));
    assert_eq!(modern.stop, PippinMacZoneStop::UnsupportedFormat);
    assert!(modern.free_master_pointers.is_none());
    assert!(modern.blocks.is_empty());

    let zero_cap = ext.pippin_mac_zone(0x2c00, 0);
    assert_eq!(zero_cap.stop, PippinMacZoneStop::Truncated);
    assert!(zero_cap.blocks.is_empty());

    let trunc = ext.pippin_mac_zone(0x2c00, 2);
    assert_eq!(trunc.stop, PippinMacZoneStop::Truncated);
    assert_eq!(trunc.blocks.len(), 2);

    let full = ext.pippin_mac_zone(0x2c00, 5);
    assert_eq!(full.stop, PippinMacZoneStop::Complete);
    assert_eq!(full.blocks.len(), 5);
    assert_eq!(full.allocated_bytes, 0x50);

    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_mac_zone_detects_cyclic_out_of_bounds_and_overlong_mp_chains() {
    let mut words = Vec::new();
    zero_words(&mut words, 0x2000, 0x0800);

    // 0x2000: self-loop hFstFree (0x2040 -> 0x2040).
    write_zone_header(&mut words, 0x2000, 0x2054, 0x2040, 0, 0x01);
    write_block_32(&mut words, 0x2034, 0x40, 0, 0, 0x20, 0x2000);
    store(&mut words, 0x2040, 0x2040);

    // 0x2100: 2-node cycle hFstFree (0x2140 -> 0x2144 -> 0x2140).
    write_zone_header(&mut words, 0x2100, 0x2154, 0x2140, 0, 0x01);
    write_block_32(&mut words, 0x2134, 0x40, 0, 0, 0x20, 0x2100);
    store(&mut words, 0x2140, 0x2144);
    store(&mut words, 0x2144, 0x2140);

    // 0x2200: out-of-bounds hFstFree pointing outside [first_block, bkLim).
    write_zone_header(&mut words, 0x2200, 0x2254, 0x0100, 0, 0x01);
    write_block_32(&mut words, 0x2234, 0x40, 0, 0, 0x20, 0x2200);

    // 0x2400: acyclic chain of PIPPIN_MAC_MAX_FREE_MP_WALK + 4 master pointers.
    let chain_len = u32::try_from(PIPPIN_MAC_MAX_FREE_MP_WALK + 4).unwrap();
    let block_size = 12 + chain_len * 4;
    let first_mp = 0x2434 + 12;
    write_zone_header(&mut words, 0x2400, 0x2434 + block_size, first_mp, 0, 0x01);
    write_block_32(&mut words, 0x2434, 0x40, 0, 0, block_size, 0x2400);
    words.extend([
        0x3fc0_0000 | (first_mp >> 16),
        0x63de_0000 | (first_mp & 0xffff),
        0x3860_0000 | (chain_len - 1),
        0x7c69_03a6, // mtctr r3
        0x3bfe_0004, // addi r31,r30,4
        0x93fe_0000, // stw r31,0(r30)
        0x3bde_0004, // addi r30,r30,4
        0x4200_fff4, // bdnz -12
    ]);

    let mut session = run_to_end(words);
    let hash = session.state_hash().unwrap();
    let ext = session.pippin_ext().unwrap();

    let self_loop = ext
        .pippin_mac_zone(0x2000, 16)
        .free_master_pointers
        .unwrap();
    assert_eq!(
        (self_loop.count, self_loop.stop),
        (1, PippinMacChainStop::Cycle)
    );

    let two_cycle = ext
        .pippin_mac_zone(0x2100, 16)
        .free_master_pointers
        .unwrap();
    assert_eq!(
        (two_cycle.count, two_cycle.stop),
        (2, PippinMacChainStop::Cycle)
    );

    let oob = ext
        .pippin_mac_zone(0x2200, 16)
        .free_master_pointers
        .unwrap();
    assert_eq!((oob.count, oob.stop), (0, PippinMacChainStop::OutOfBounds));

    let capped = ext
        .pippin_mac_zone(0x2400, 16)
        .free_master_pointers
        .unwrap();
    assert_eq!(
        (capped.count, capped.stop),
        (
            PIPPIN_MAC_MAX_FREE_MP_WALK,
            PippinMacChainStop::LimitReached
        )
    );

    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_mac_follows_data_translation_without_touching_mmu_registers() {
    // Write synthetic Mac structures at physical 0x0002_0000, then remap
    // effective 0x0000_0000..0x0001_FFFF -> physical 0x0002_0000 via DBAT0.
    let phys = 0x0002_0000;
    let mut mapped = Vec::new();
    zero_words(&mut mapped, 0, 0x0800);
    zero_words(&mut mapped, phys, 0x0a00);
    store(&mut mapped, phys + 0x016a, 0x0000_007b); // Ticks = 123
    store(&mut mapped, phys + 0x02a6, 0x0000_2000); // SysZone (effective)
    store(&mut mapped, phys + 0x0400, 0xffc0_1111); // OS $A000
    store(&mut mapped, phys + 0x02ae, 0xffc0_0000); // ROMBase
    write_zone_header(&mut mapped, phys + 0x2000, 0x2044, 0, 0x10, 0x01);
    write_block_32(&mut mapped, phys + 0x2034, 0x00, 0, 0, 0x10, 0);
    mtspr_imm(&mut mapped, 536, 0x0000_0002); // DBAT0U: EA 0x0000_0000, 128 KiB, Vs=1
    mtspr_imm(&mut mapped, 537, 0x0002_0002); // DBAT0L: PA 0x0002_0000, PP=RW
    mtmsr_imm(&mut mapped, 0x0050); // MSR = IP | DR

    let mut session = run_to_end(mapped);
    let hash = session.state_hash().unwrap();
    let ext = session.pippin_ext().unwrap();
    let view = ext.pippin_mac();
    assert_eq!(view.low_memory.unwrap().ticks, 123);
    assert_eq!(view.zones.len(), 1);
    assert_eq!(view.zones[0].stop, PippinMacZoneStop::Complete);
    assert_eq!(view.zones[0].free_bytes, 0x10);
    assert_eq!(ext.pippin_mac_trap(0xa000).unwrap().target, 0xffc0_1111);
    assert_eq!(session.state_hash().unwrap(), hash);

    // Now enable MSR[DR] with no valid BAT or TLB entry for low memory.
    let mut unmapped = Vec::new();
    mtmsr_imm(&mut unmapped, 0x0050); // MSR = IP | DR
    let mut unmapped_session = run_to_end(unmapped);
    let before_cpu = unmapped_session.system().machine().cpu().clone();
    let unmapped_hash = unmapped_session.state_hash().unwrap();
    let ext = unmapped_session.pippin_ext().unwrap();
    let missing = ext.pippin_mac();
    assert!(missing.low_memory.is_none());
    assert!(missing.traps.is_none());
    assert!(missing.zones.is_empty());
    assert!(missing.emulator.a_line_vector.is_none());
    assert!(missing.emulator.f_line_vector.is_none());
    assert_eq!(ext.pippin_mac_trap(0xa000), Err(DebugError::Unavailable));
    assert_eq!(
        ext.pippin_mac_zone(0x2000, 16).stop,
        PippinMacZoneStop::Unreadable
    );
    assert_eq!(unmapped_session.system().machine().cpu(), &before_cpu);
    assert_eq!(unmapped_session.state_hash().unwrap(), unmapped_hash);
}

#[test]
fn pippin_mac_inspection_preserves_raster_pcm_trace_and_state() {
    let mut words = Vec::new();
    zero_words(&mut words, 0, 0x0900);
    store(&mut words, 0x016a, 42);
    store(&mut words, 0x02a6, 0x2000);
    write_zone_header(&mut words, 0x2000, 0x2054, 0, 0x20, 0x01);
    write_block_32(&mut words, 0x2034, 0x00, 0, 0, 0x20, 0);
    let inspect_at = next_pc(&words);
    let rom = raster(words);

    let make = || start(Launch::new(Model::Atmark, rom.clone(), CivilTime::MIN));
    let mut plain = make();
    let mut inspected = make();
    let expected = run(&mut plain, RETAIN);

    let id = inspected.set_rule(at(inspect_at)).unwrap();
    stop(&mut inspected);
    let paused_hash = inspected.state_hash().unwrap();
    let paused_saved = inspected.save_bytes(StateContext::File).unwrap();
    let paused_trace = inspected.pippin_ext().unwrap().pippin_trace();
    for _ in 0..2 {
        let ext = inspected.pippin_ext().unwrap();
        let mac = ext.pippin_mac();
        assert_eq!(mac.low_memory.unwrap().ticks, 42);
        assert_eq!(mac.zones[0].free_bytes, 0x20);
        let _ = ext.pippin_mac_trap(0xa000).unwrap();
        let _ = ext.pippin_mac_zone(0x2000, 8);
    }
    assert_eq!(inspected.state_hash().unwrap(), paused_hash);
    assert_eq!(
        inspected.save_bytes(StateContext::File).unwrap(),
        paused_saved
    );
    assert_eq!(inspected.pippin_ext().unwrap().pippin_trace(), paused_trace);

    inspected.clear_rule(id).unwrap();
    let actual = run(&mut inspected, RETAIN);
    assert_eq!(
        (actual.first, actual.count),
        (expected.first, expected.count)
    );
    assert_eq!(inspected.pcm.frames, plain.pcm.frames);
    assert!(inspected.digests().is_some());
    assert_eq!(inspected.digests(), plain.digests());
    assert_eq!(
        inspected.retained_picture().unwrap().pixels,
        plain.retained_picture().unwrap().pixels
    );
    assert_eq!(
        inspected.pippin_ext().unwrap().pippin_trace(),
        plain.pippin_ext().unwrap().pippin_trace()
    );
    assert_eq!(inspected.state_hash().unwrap(), plain.state_hash().unwrap());
}
