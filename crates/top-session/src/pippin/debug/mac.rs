// SPDX-License-Identifier: MPL-2.0
//! # Pippin Macintosh-aware debugger views (P-9)
//!
//! ## Overview and structure map
//!
//! Passively decodes documented Classic Mac OS low-memory globals, trap
//! dispatch tables, 68k exception vectors, `ExpandMemRec` header and Memory
//! Manager heap zones from guest memory through [`PIPPIN_DATA`] at a published
//! cut. All structures are big-endian.
//!
//! Low-memory addresses (`0x0000..0x1DFF`):
//! - `0x0028` (4): 68k vector 10 (A-line trap dispatcher) \[2]
//! - `0x002C` (4): 68k vector 11 (line-1111 emulator) \[2]
//! - `0x0108` (4): `MemTop`, `0x010C` (4): `BufPtr`, `0x0114` (4): `HeapEnd`,
//!   `0x0118` (4): `TheZone`, `0x012F` (1): `CPUFlag`, `0x0130` (4): `ApplLimit`,
//!   `0x016A` (4): `Ticks`, `0x020C` (4): `Time`, `0x0210` (2): `BootDrive`,
//!   `0x0220` (2): `MemErr`, `0x028E` (2): `ROM85`, `0x02A6` (4): `SysZone`,
//!   `0x02AA` (4): `ApplZone`, `0x02AE` (4): `ROMBase`, `0x02B2` (4): `RAMBase`,
//!   `0x02B6` (4): `ExpandMem` (`emVersion` at `+0x00`, `emSize` at `+0x02`) \[1, 2]
//! - `0x0400..0x07FF`: `OSTable` (256 × 4-byte trap targets) \[2]
//! - `0x0900` (2): `CurApRefNum`, `0x0904` (4): `CurrentA5`,
//!   `0x0908` (4): `CurStackBase`, `0x0910` (32): `CurApName` (`Str31`),
//!   `0x0AF0` (2): `DSErrCode` (`SysErr`), `0x0CB2` (1): `MMU32Bit` \[2]
//! - `0x0E00..0x1DFF`: `ToolTable` (1024 × 4-byte trap targets; `_Unimplemented`
//!   `$A89F` at index `0x09F`, address `0x107C`) \[2]
//!
//! Heap zone (`Zone`, 52 bytes = `0x34`) and classic block headers \[1, 3]:
//! - `Zone`: `bkLim` (`+0x00`), `purgePtr` (`+0x04`), `hFstFree` (`+0x08`),
//!   `zcbFree` (`+0x0C`), `gzProc` (`+0x10`), `moreMast` (`+0x14`),
//!   `flags` (`+0x16`), `cntRel` (`+0x18`), `maxRel` (`+0x1A`),
//!   `cntNRel` (`+0x1C`), `heapType` (`+0x1E`), `unused` (`+0x1F`),
//!   `cntEmpty` (`+0x20`), `cntHandles` (`+0x22`), `minCBFree` (`+0x24`),
//!   `purgeProc` (`+0x28`), `sparePtr` (`+0x2C`), `allocPtr` (`+0x30`),
//!   first block at `+0x34`.
//! - 24-bit block header (8 bytes): byte 0 bits 7..6 = tag (`0` free,
//!   `1` non-relocatable, `2` relocatable), bits 3..0 = size correction;
//!   bytes 1..3 = 24-bit physical size; bytes 4..7 = tag word.
//! - 32-bit block header (12 bytes, `heapType & 0x01 != 0`): byte 0 bits 7..6 =
//!   tag, byte 1 = master-pointer flags, byte 3 = size correction;
//!   bytes 4..7 = 32-bit physical size; bytes 8..11 = tag word.
//!
//! ## Behaviour and quirks
//!
//! 1. All reads go through [`Probe::peek`] in [`PIPPIN_DATA`], so inspection
//!    honours `MSR[DR]`, DBATs and DTLB without touching TLB replacement state,
//!    miss registers or board devices (policy).
//! 2. `CurApName` clamps lengths above 31 to the 31-byte `Str31` buffer while
//!    preserving `raw_len` so malformed RAM is visible without panicking.
//! 3. Heap zone walks enforce strict monotonicity (`physical_size >= 12`,
//!    even size, `size_correction` within payload, `next <= bk_lim`, stopping
//!    at the `bkLim` trailer block without counting it) and hard caps
//!    (`PIPPIN_MAC_MAX_ZONE_BLOCKS`). `hFstFree` walks track visited addresses
//!    and cap length at `PIPPIN_MAC_MAX_FREE_MP_WALK` so cycles terminate
//!    immediately.
//! 4. Modern Memory Manager zones (`heapType & 0x02 != 0`) report their
//!    documented `Zone` header and stop with `UnsupportedFormat` rather than
//!    guessing undocumented internal block layouts.
//! 5. `PowerPC` `SPRG0..SPRG3` are reported directly from the CPU register
//!    file; private `NanoKernel` / 68k-emulator control-block internals are
//!    intentionally not decoded.
//!
//! ## Known unknowns
//!
//! Undocumented `NanoKernel`, Modern Memory Manager and 68k-emulator private
//! control-block layouts are out of scope for passive documented-structure
//! inspection (clean-room policy).
//!
//! ## References
//!
//! - \[1] Apple Computer, *Inside Macintosh: Memory*, ch. 1–2 (`Zone` record,
//!   block headers, low-memory Memory Manager globals) and `MacMemory.h`
//!   (`k32BitHeap`, `kNewStyleHeap`).
//! - \[2] Apple Computer, *Inside Macintosh: Operating System Utilities* &
//!   *Processes* (low-memory globals, `OSTable` `0x0400`, `ToolTable` `0x0E00`,
//!   `_Unimplemented` `$A89F`, `ExpandMemRec`).
//! - \[3] Apple Computer, *`MacsBug` Reference and Debugging Guide* (24-bit and
//!   32-bit heap block header formats).
//! - \[4] `crates/top-session/src/pippin/debug.rs:195-215` (passive page peek).

use alloc::{collections::BTreeSet, vec::Vec};

use top_host_api::{
    DebugError, PIPPIN_DATA, PIPPIN_MAC_MAX_FREE_MP_WALK, PIPPIN_MAC_MAX_ZONE_BLOCKS,
    PIPPIN_MAC_SUMMARY_BLOCKS, PippinMac, PippinMacBlock, PippinMacBlockKind, PippinMacChainStop,
    PippinMacEmulatorContext, PippinMacExpandMem, PippinMacFreeMasterPointers, PippinMacHeapFormat,
    PippinMacLowMemory, PippinMacPascalString, PippinMacTrap, PippinMacTrapKind,
    PippinMacTrapTables, PippinMacZone, PippinMacZoneHeader, PippinMacZoneStop, Probe,
};

use super::PippinSession;

const ADDR_A_LINE_VECTOR: u32 = 0x0028;
const ADDR_F_LINE_VECTOR: u32 = 0x002C;

const LOW_MEM_BASE: usize = 0x0108;
const LOW_MEM_END: usize = 0x0CB3;
const LOW_MEM_LEN: usize = LOW_MEM_END - LOW_MEM_BASE;

const ADDR_MEM_TOP: usize = 0x0108;
const ADDR_BUF_PTR: usize = 0x010C;
const ADDR_HEAP_END: usize = 0x0114;
const ADDR_THE_ZONE: usize = 0x0118;
const ADDR_CPU_FLAG: usize = 0x012F;
const ADDR_APPL_LIMIT: usize = 0x0130;
const ADDR_TICKS: usize = 0x016A;
const ADDR_TIME: usize = 0x020C;
const ADDR_BOOT_DRIVE: usize = 0x0210;
const ADDR_MEM_ERR: usize = 0x0220;
const ADDR_ROM85: usize = 0x028E;
const ADDR_SYS_ZONE: usize = 0x02A6;
const ADDR_APPL_ZONE: usize = 0x02AA;
const ADDR_ROM_BASE: usize = 0x02AE;
const ADDR_RAM_BASE: usize = 0x02B2;
const ADDR_EXPAND_MEM: usize = 0x02B6;
const ADDR_CUR_AP_REF_NUM: usize = 0x0900;
const ADDR_CURRENT_A5: usize = 0x0904;
const ADDR_CUR_STACK_BASE: usize = 0x0908;
const ADDR_CUR_AP_NAME: usize = 0x0910;
const ADDR_DS_ERR_CODE: usize = 0x0AF0;
const ADDR_MMU_32BIT: usize = 0x0CB2;

const OS_TABLE_BASE: u32 = 0x0400;
const OS_TABLE_ENTRIES: u16 = 256;
const OS_TABLE_BYTES: usize = 256 * 4;

const TOOL_TABLE_BASE: u32 = 0x0E00;
const TOOL_TABLE_ENTRIES: u16 = 1024;
const TOOL_TABLE_BYTES: usize = 1024 * 4;
const UNIMPLEMENTED_INDEX: usize = 0x09F;
const UNIMPLEMENTED_ADDR: u32 = 0x107C;
const _: () = assert!(TOOL_TABLE_BASE + 4 * 0x09F == UNIMPLEMENTED_ADDR);

const LOW_MEM_BASE_ADDR: u32 = 0x0108;
const ROM_BASE_ADDR: u32 = 0x02AE;
const ROM_WINDOW_BYTES: u32 = 4 * 1024 * 1024;

const ZONE_HEADER_LEN: usize = 0x34;
const ZONE_HEADER_BYTES: u32 = 0x34;
const MIN_CLASSIC_BLOCK_BYTES: u32 = 12;
const BLOCK_HEADER_24: u32 = 8;
const BLOCK_HEADER_24_LEN: usize = 8;
const BLOCK_HEADER_32: u32 = 12;
const BLOCK_HEADER_32_LEN: usize = 12;
const _: () = assert!(MIN_CLASSIC_BLOCK_BYTES >= BLOCK_HEADER_32);

const HEAP_32BIT: u8 = 0x01;
const HEAP_NEW_STYLE: u8 = 0x02;

fn read_bytes(session: &PippinSession, address: u32, out: &mut [u8]) -> Result<(), DebugError> {
    session.peek(PIPPIN_DATA, u64::from(address), out)
}

fn read_u32(session: &PippinSession, address: u32) -> Result<u32, DebugError> {
    let mut raw = [0_u8; 4];
    read_bytes(session, address, &mut raw)?;
    Ok(u32::from_be_bytes(raw))
}

fn low_u32(buf: &[u8; LOW_MEM_LEN], address: usize) -> u32 {
    let off = address - LOW_MEM_BASE;
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn low_u16(buf: &[u8; LOW_MEM_LEN], address: usize) -> u16 {
    let off = address - LOW_MEM_BASE;
    u16::from_be_bytes([buf[off], buf[off + 1]])
}

fn low_i16(buf: &[u8; LOW_MEM_LEN], address: usize) -> i16 {
    let off = address - LOW_MEM_BASE;
    i16::from_be_bytes([buf[off], buf[off + 1]])
}

fn low_u8(buf: &[u8; LOW_MEM_LEN], address: usize) -> u8 {
    buf[address - LOW_MEM_BASE]
}

fn low_pascal_string(buf: &[u8; LOW_MEM_LEN], address: usize) -> PippinMacPascalString {
    let off = address - LOW_MEM_BASE;
    let raw_len = buf[off];
    let len = raw_len.min(31);
    let mut bytes = [0_u8; 31];
    bytes.copy_from_slice(&buf[off + 1..off + 32]);
    PippinMacPascalString {
        raw_len,
        len,
        bytes,
    }
}

fn read_low_memory(session: &PippinSession) -> Option<PippinMacLowMemory> {
    let mut buf = [0_u8; LOW_MEM_LEN];
    read_bytes(session, LOW_MEM_BASE_ADDR, &mut buf).ok()?;
    Some(PippinMacLowMemory {
        mem_top: low_u32(&buf, ADDR_MEM_TOP),
        buf_ptr: low_u32(&buf, ADDR_BUF_PTR),
        heap_end: low_u32(&buf, ADDR_HEAP_END),
        the_zone: low_u32(&buf, ADDR_THE_ZONE),
        cpu_flag: low_u8(&buf, ADDR_CPU_FLAG),
        appl_limit: low_u32(&buf, ADDR_APPL_LIMIT),
        ticks: low_u32(&buf, ADDR_TICKS),
        time: low_u32(&buf, ADDR_TIME),
        boot_drive: low_i16(&buf, ADDR_BOOT_DRIVE),
        mem_err: low_i16(&buf, ADDR_MEM_ERR),
        rom85: low_u16(&buf, ADDR_ROM85),
        sys_zone: low_u32(&buf, ADDR_SYS_ZONE),
        appl_zone: low_u32(&buf, ADDR_APPL_ZONE),
        rom_base: low_u32(&buf, ADDR_ROM_BASE),
        ram_base: low_u32(&buf, ADDR_RAM_BASE),
        expand_mem: low_u32(&buf, ADDR_EXPAND_MEM),
        cur_ap_ref_num: low_i16(&buf, ADDR_CUR_AP_REF_NUM),
        current_a5: low_u32(&buf, ADDR_CURRENT_A5),
        cur_stack_base: low_u32(&buf, ADDR_CUR_STACK_BASE),
        cur_ap_name: low_pascal_string(&buf, ADDR_CUR_AP_NAME),
        sys_err: low_i16(&buf, ADDR_DS_ERR_CODE),
        mmu_32bit: low_u8(&buf, ADDR_MMU_32BIT),
    })
}

fn read_expand_mem(session: &PippinSession, address: u32) -> Option<PippinMacExpandMem> {
    if address == 0 || address & 1 != 0 {
        return None;
    }
    let mut raw = [0_u8; 6];
    read_bytes(session, address, &mut raw).ok()?;
    Some(PippinMacExpandMem {
        address,
        version: u16::from_be_bytes([raw[0], raw[1]]),
        size: u32::from_be_bytes([raw[2], raw[3], raw[4], raw[5]]),
    })
}

fn count_implemented(table: &[u8], unimplemented: u32) -> u16 {
    let mut count: u16 = 0;
    for chunk in table.chunks_exact(4) {
        let entry = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if entry != 0 && entry != unimplemented {
            count += 1;
        }
    }
    count
}

fn read_trap_tables(session: &PippinSession) -> Option<PippinMacTrapTables> {
    let mut os_table = [0_u8; OS_TABLE_BYTES];
    let mut tool_table = [0_u8; TOOL_TABLE_BYTES];
    read_bytes(session, OS_TABLE_BASE, &mut os_table).ok()?;
    read_bytes(session, TOOL_TABLE_BASE, &mut tool_table).ok()?;
    let uoff = UNIMPLEMENTED_INDEX * 4;
    let unimplemented_trap = u32::from_be_bytes([
        tool_table[uoff],
        tool_table[uoff + 1],
        tool_table[uoff + 2],
        tool_table[uoff + 3],
    ]);
    Some(PippinMacTrapTables {
        os_table_base: OS_TABLE_BASE,
        os_table_entries: OS_TABLE_ENTRIES,
        os_implemented: count_implemented(&os_table, unimplemented_trap),
        tool_table_base: TOOL_TABLE_BASE,
        tool_table_entries: TOOL_TABLE_ENTRIES,
        toolbox_implemented: count_implemented(&tool_table, unimplemented_trap),
        unimplemented_trap,
    })
}

fn zone_u32(raw: &[u8; ZONE_HEADER_LEN], off: usize) -> u32 {
    u32::from_be_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
}

fn zone_u16(raw: &[u8; ZONE_HEADER_LEN], off: usize) -> u16 {
    u16::from_be_bytes([raw[off], raw[off + 1]])
}

fn zone_i16(raw: &[u8; ZONE_HEADER_LEN], off: usize) -> i16 {
    i16::from_be_bytes([raw[off], raw[off + 1]])
}

fn parse_zone_header(raw: &[u8; ZONE_HEADER_LEN]) -> PippinMacZoneHeader {
    PippinMacZoneHeader {
        bk_lim: zone_u32(raw, 0x00),
        purge_ptr: zone_u32(raw, 0x04),
        h_fst_free: zone_u32(raw, 0x08),
        zcb_free: zone_u32(raw, 0x0C),
        gz_proc: zone_u32(raw, 0x10),
        more_mast: zone_i16(raw, 0x14),
        flags: zone_u16(raw, 0x16),
        cnt_rel: zone_u16(raw, 0x18),
        max_rel: zone_u16(raw, 0x1A),
        cnt_nrel: zone_u16(raw, 0x1C),
        heap_type: raw[0x1E],
        unused: raw[0x1F],
        cnt_empty: zone_u16(raw, 0x20),
        cnt_handles: zone_u16(raw, 0x22),
        min_cb_free: zone_u32(raw, 0x24),
        purge_proc: zone_u32(raw, 0x28),
        spare_ptr: zone_u32(raw, 0x2C),
        alloc_ptr: zone_u32(raw, 0x30),
    }
}

const fn heap_format(heap_type: u8) -> PippinMacHeapFormat {
    if heap_type & HEAP_NEW_STYLE != 0 {
        PippinMacHeapFormat::Modern
    } else if heap_type & HEAP_32BIT != 0 {
        PippinMacHeapFormat::Bit32
    } else {
        PippinMacHeapFormat::Bit24
    }
}

const fn decode_block_kind(tag_byte: u8) -> Option<PippinMacBlockKind> {
    match tag_byte >> 6 {
        0 => Some(PippinMacBlockKind::Free),
        1 => Some(PippinMacBlockKind::NonRelocatable),
        2 => Some(PippinMacBlockKind::Relocatable),
        _ => None,
    }
}

fn decode_block(
    format: PippinMacHeapFormat,
    address: u32,
    bk_lim: u32,
    raw: &[u8],
) -> Option<(PippinMacBlock, u32)> {
    let (header_size, kind, flags, size_correction, physical_size, tag_word) = match format {
        PippinMacHeapFormat::Bit24 => {
            let kind = decode_block_kind(raw[0])?;
            let size_correction = raw[0] & 0x0F;
            let physical_size = u32::from_be_bytes([0, raw[1], raw[2], raw[3]]);
            let tag_word = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
            (
                BLOCK_HEADER_24,
                kind,
                0,
                size_correction,
                physical_size,
                tag_word,
            )
        }
        PippinMacHeapFormat::Bit32 => {
            let kind = decode_block_kind(raw[0])?;
            let flags = raw[1];
            let size_correction = raw[3];
            let physical_size = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
            let tag_word = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]);
            (
                BLOCK_HEADER_32,
                kind,
                flags,
                size_correction,
                physical_size,
                tag_word,
            )
        }
        PippinMacHeapFormat::Modern => return None,
    };
    if physical_size < MIN_CLASSIC_BLOCK_BYTES || physical_size & 1 != 0 {
        return None;
    }
    let overhead = header_size.checked_add(u32::from(size_correction))?;
    if overhead > physical_size {
        return None;
    }
    let next = address.checked_add(physical_size)?;
    if next > bk_lim {
        return None;
    }
    let data_address = address.checked_add(header_size)?;
    let block = PippinMacBlock {
        address,
        data_address,
        kind,
        physical_size,
        logical_size: physical_size - overhead,
        size_correction,
        flags,
        tag_word,
    };
    Some((block, next))
}

fn walk_free_master_pointers(
    session: &PippinSession,
    head: u32,
    first_block: u32,
    bk_lim: u32,
) -> PippinMacFreeMasterPointers {
    let mut visited = BTreeSet::new();
    let mut current = head;
    let mut count = 0;
    let stop = loop {
        if current == 0 {
            break PippinMacChainStop::Complete;
        }
        let in_bounds = current & 1 == 0
            && current >= first_block
            && current.checked_add(4).is_some_and(|end| end <= bk_lim);
        if !in_bounds {
            break PippinMacChainStop::OutOfBounds;
        }
        if visited.contains(&current) {
            break PippinMacChainStop::Cycle;
        }
        if count >= PIPPIN_MAC_MAX_FREE_MP_WALK {
            break PippinMacChainStop::LimitReached;
        }
        let Ok(next) = read_u32(session, current) else {
            break PippinMacChainStop::Unreadable;
        };
        visited.insert(current);
        count += 1;
        current = next;
    };
    PippinMacFreeMasterPointers { head, count, stop }
}

const fn empty_zone(address: u32, stop: PippinMacZoneStop) -> PippinMacZone {
    PippinMacZone {
        address,
        header: None,
        format: None,
        blocks: Vec::new(),
        free_bytes: 0,
        allocated_bytes: 0,
        free_master_pointers: None,
        stop,
    }
}

pub(super) fn zone(session: &PippinSession, address: u32, max_blocks: usize) -> PippinMacZone {
    if address == 0 || address & 1 != 0 {
        return empty_zone(address, PippinMacZoneStop::InvalidAddress);
    }
    let Some(first_block) = address.checked_add(ZONE_HEADER_BYTES) else {
        return empty_zone(address, PippinMacZoneStop::InvalidHeader);
    };
    let mut raw_header = [0_u8; ZONE_HEADER_LEN];
    if read_bytes(session, address, &mut raw_header).is_err() {
        return empty_zone(address, PippinMacZoneStop::Unreadable);
    }
    let header = parse_zone_header(&raw_header);
    let format = heap_format(header.heap_type);
    if header.bk_lim < first_block {
        return PippinMacZone {
            address,
            header: Some(header),
            format: Some(format),
            blocks: Vec::new(),
            free_bytes: 0,
            allocated_bytes: 0,
            free_master_pointers: None,
            stop: PippinMacZoneStop::InvalidHeader,
        };
    }
    let header_len = match format {
        PippinMacHeapFormat::Bit24 => BLOCK_HEADER_24_LEN,
        PippinMacHeapFormat::Bit32 => BLOCK_HEADER_32_LEN,
        PippinMacHeapFormat::Modern => {
            return PippinMacZone {
                address,
                header: Some(header),
                format: Some(format),
                blocks: Vec::new(),
                free_bytes: 0,
                allocated_bytes: 0,
                free_master_pointers: None,
                stop: PippinMacZoneStop::UnsupportedFormat,
            };
        }
    };
    let free_master_pointers = Some(walk_free_master_pointers(
        session,
        header.h_fst_free,
        first_block,
        header.bk_lim,
    ));
    let limit = max_blocks.min(PIPPIN_MAC_MAX_ZONE_BLOCKS);
    let mut blocks = Vec::new();
    let mut free_bytes: u64 = 0;
    let mut allocated_bytes: u64 = 0;
    let mut current = first_block;
    let mut raw_block = [0_u8; BLOCK_HEADER_32_LEN];
    let stop = loop {
        if current == header.bk_lim {
            break PippinMacZoneStop::Complete;
        }
        if blocks.len() >= limit {
            break PippinMacZoneStop::Truncated;
        }
        if current
            .checked_add(MIN_CLASSIC_BLOCK_BYTES)
            .is_none_or(|end| end > header.bk_lim)
        {
            break PippinMacZoneStop::MalformedBlock;
        }
        let slice = &mut raw_block[..header_len];
        if read_bytes(session, current, slice).is_err() {
            break PippinMacZoneStop::Unreadable;
        }
        let Some((block, next)) = decode_block(format, current, header.bk_lim, slice) else {
            break PippinMacZoneStop::MalformedBlock;
        };
        if block.kind == PippinMacBlockKind::Free {
            free_bytes += u64::from(block.physical_size);
        } else {
            allocated_bytes += u64::from(block.physical_size);
        }
        blocks.push(block);
        current = next;
    };
    PippinMacZone {
        address,
        header: Some(header),
        format: Some(format),
        blocks,
        free_bytes,
        allocated_bytes,
        free_master_pointers,
        stop,
    }
}

pub(super) fn trap(session: &PippinSession, trap_word: u16) -> Result<PippinMacTrap, DebugError> {
    if trap_word & 0xF000 != 0xA000 {
        return Err(DebugError::InvalidTarget);
    }
    let (kind, index, table_address) = if trap_word & 0x0800 == 0 {
        let index = trap_word & 0x00FF;
        (
            PippinMacTrapKind::Os,
            index,
            OS_TABLE_BASE + u32::from(index) * 4,
        )
    } else {
        let index = trap_word & 0x03FF;
        (
            PippinMacTrapKind::Toolbox,
            index,
            TOOL_TABLE_BASE + u32::from(index) * 4,
        )
    };
    let target = read_u32(session, table_address)?;
    let unimplemented_vec = read_u32(session, UNIMPLEMENTED_ADDR).ok();
    let unimplemented = target == 0 || unimplemented_vec == Some(target);
    let rom_base = read_u32(session, ROM_BASE_ADDR).unwrap_or(0);
    let in_rom = rom_base != 0
        && target
            .checked_sub(rom_base)
            .is_some_and(|offset| offset < ROM_WINDOW_BYTES);
    Ok(PippinMacTrap {
        trap_word,
        kind,
        index,
        table_address,
        target,
        unimplemented,
        in_rom,
    })
}

pub(super) fn snapshot(session: &PippinSession) -> PippinMac {
    let low_memory = read_low_memory(session);
    let emulator = PippinMacEmulatorContext {
        a_line_vector: read_u32(session, ADDR_A_LINE_VECTOR).ok(),
        f_line_vector: read_u32(session, ADDR_F_LINE_VECTOR).ok(),
        expand_mem: low_memory.and_then(|low| read_expand_mem(session, low.expand_mem)),
        sprg: session.system().machine().cpu().reg.sprg,
    };
    let traps = read_trap_tables(session);
    let mut zones = Vec::new();
    if let Some(low) = low_memory {
        let mut seen = BTreeSet::new();
        for addr in [low.sys_zone, low.appl_zone, low.the_zone] {
            if addr != 0 && seen.insert(addr) {
                zones.push(zone(session, addr, PIPPIN_MAC_SUMMARY_BLOCKS));
            }
        }
    }
    PippinMac {
        cut: session.cut(),
        low_memory,
        emulator,
        traps,
        zones,
    }
}
