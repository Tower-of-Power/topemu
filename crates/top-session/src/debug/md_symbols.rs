// SPDX-License-Identifier: MPL-2.0
//! Stopped CPU windows for MD symbol imports. A scope names storage in one
//! machine installation. RAM names follow the slot across ordinary writes.
//! The host drops imports at discontinuities. No CDL capture is required.
//!
//! 1. Ask the same passive decoders as the CPU listing for every lane. Split
//!    aligned 4 KiB pages until both coordinates advance linearly. This also
//!    handles single-lane SRAM, interleaved words, cell and dot aliases.
//! 2. Use the same producer and store IDs as physical coverage. The
//!    combined board keeps CD IDs and appends the adapter stores.
//! 3. Named device ports have a separate debugger namespace. No storage
//!    read, evidence claim or disassembly is implied by a port binding.
//! 4. The static analyzer needs whole SH-2 windows. Boot ROM and SDRAM are
//!    linear. The cartridge follows the live mapper one longword at a time,
//!    and a longword that selects a save lane is not code (U-0262).
//!
//! References (model contracts): `crates/top-cart/src/origin.rs:36-165`,
//! `crates/top-mcd/src/word.rs:300-346`, `crates/top-core/src/x32/decode.rs:36-115`,
//! `crates/top-core/src/x32cd/debugger.rs:36-54`,
//! `crates/top-host-api/src/debug/family/md.rs:284-295`.

use super::md_evidence::{MAIN, SOUND, SUB};
use crate::{M68K, SH_MASTER, SH_SLAVE, SUB_68K, Z80, mars_debug::sh_producer};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU8;
use top_core::{
    S32xCd,
    observe::{MdCartByte as Byte, mars, mcd, svp},
};
use top_host_api::{
    DebugError, MD_SSP1601, MdProbeExt, MdSh2Map, MdSh2Window, SourceId,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::md::{Board, PORTS, Processor};

pub(super) fn storage(lane: Byte) -> Option<(StoreId, u32)> {
    match lane {
        Byte::Program { offset, .. } => Some((mars::PROGRAM, offset)),
        Byte::Sram(offset) => Some((mars::SRAM, offset)),
        Byte::CdBackup(offset) => Some((mcd::BACKUP, offset)),
        Byte::Storage(store, offset) => Some((store, offset)),
        _ => None,
    }
}

pub(super) fn descriptor(
    md: &dyn MdProbeExt,
    board: Board,
    source: SourceId,
) -> Result<(ProducerDescriptor, Processor, u8), DebugError> {
    let cpu = md
        .cpus()
        .iter()
        .find(|cpu| cpu.source == source)
        .ok_or(DebugError::InvalidTarget)?;
    let (id, processor, master, isa) = match source {
        M68K => (MAIN, Processor::Main, 0, "m68000"),
        Z80 => (SOUND, Processor::Sound, 1, "z80"),
        SUB_68K if board.cd => (SUB, Processor::Sub, 7, "m68000"),
        SH_MASTER if board.mars => (sh_producer(board.cd, 0), Processor::Master, 3, "sh2"),
        SH_SLAVE if board.mars => (sh_producer(board.cd, 1), Processor::Slave, 4, "sh2"),
        _ if source == MD_SSP1601.source => {
            return Ok((super::svp::DSP, Processor::Svp, top_core::SSP1601_MASTER));
        }
        _ => return Err(DebugError::InvalidTarget),
    };
    Ok((
        ProducerDescriptor {
            id,
            name: cpu.name,
            source: Some(source),
            space: cpu.space,
            unit: NonZeroU8::MIN,
            kind: ProducerKind::Cpu { isa },
        },
        processor,
        master,
    ))
}

pub(crate) fn scope(
    md: &dyn MdProbeExt,
    board: Board,
    source: SourceId,
    pc: u32,
    decode: impl Fn(u8, u32) -> Option<Byte>,
) -> Result<LocationScope, DebugError> {
    let (producer, cpu, master) = descriptor(md, board, source)?;
    let svp = if cpu == Processor::Svp {
        Some(md.md_svp()?)
    } else {
        None
    };
    let lane = |at: u32| {
        if let Some(view) = &svp {
            view.program_word(u16::try_from(at).ok()?)?;
            return Some(match at {
                0..=0x3ff => (svp::IRAM, at * 2),
                0x400..=0xfbff => (svp::PROGRAM, at * 2),
                _ => (svp::IROM, (at - 0xfc00) * 2),
            });
        }
        decode(master, at).and_then(storage).or_else(|| {
            // The writable adapter H vector is a latch in the overlay.
            let latch = board.mars && cpu == Processor::Main && (0x70..=0x73).contains(&at);
            (latch || (at >= 0x100 && board.name(cpu, at).is_some())).then_some((PORTS, at))
        })
    };
    let (store, offset) = lane(pc).ok_or(DebugError::InvalidTarget)?;
    let unit = u32::from(producer.unit.get());
    let mut count = 4096 / unit;
    let (first, start) = loop {
        let first = pc & !(count - 1);
        if let Some(start) = offset.checked_sub((pc - first) * unit) {
            if (0..count).all(|i| lane(first + i) == Some((store, start + i * unit))) {
                break (first, start);
            }
        }
        count /= 2;
    };
    let span = PhysicalSpan {
        store,
        start: u64::from(start),
        end: u64::from(start) + u64::from(count * unit),
    };
    let stores = [StoreDescriptor {
        id: store,
        name: "MD symbol window",
        byte_len: span.end,
    }];
    let planes = [EvidencePlane {
        producer: producer.id,
        store,
    }];
    let producers = [producer];
    let occurrence = OccurrenceId {
        segment: ContinuitySegment(1 + u64::from(board.cd) + 2 * u64::from(board.mars)),
        ordinal: u64::from(store.0),
    };
    EvidenceView::new(&producers, &stores, &planes, &[], 0)?.location_scope(
        producer.id,
        u64::from(first),
        span,
        occurrence,
    )
}

const SH_CART: u32 = 0x0200_0000;
const SH_SDRAM: u32 = 0x0600_0000;
pub(super) const CACHE_THROUGH: u32 = 0x2000_0000;
const CART_WINDOW: u32 = 0x40_0000;
/// The standard mapper has eight banks, and an image smaller than the window
/// repeats. Only one below 64 KiB repeats more often than this. Its remaining
/// mirrors are left out.
const MAX_RUNS: usize = 64;

/// Whole code windows of both SH-2s. `len` is the size of a store and `cart`
/// decodes one aligned longword.
pub(crate) fn sh2_maps(
    cd: bool,
    vbr: [u32; 2],
    len: impl Fn(StoreId) -> usize,
    cart: impl Fn(u32) -> Option<[Byte; 4]>,
) -> [MdSh2Map; 2] {
    let id = |store| {
        if cd {
            S32xCd::adapter_store(store)
        } else {
            store
        }
    };
    let whole = |store, address| MdSh2Window {
        store: id(store),
        address,
        offset: 0,
        len: u32::try_from(len(id(store))).unwrap_or(0),
    };
    let mut shared = cart_runs(u32::try_from(len(mars::PROGRAM)).unwrap_or(0), cart);
    shared.push(whole(mars::SDRAM, SH_SDRAM));
    [0, 1].map(|chip| {
        let mut windows = vec![whole(mars::BOOT[chip], 0)];
        windows.extend(&shared);
        windows.retain(|w| w.len != 0);
        let through: Vec<_> = windows
            .iter()
            .map(|w| MdSh2Window {
                address: w.address | CACHE_THROUGH,
                ..*w
            })
            .collect();
        windows.extend(through);
        MdSh2Map {
            producer: sh_producer(cd, chip),
            vbr: vbr[chip],
            windows,
        }
    })
}

/// Runs of the whole aperture. A mirror or a bank can put program bytes above
/// the length of the image.
fn cart_runs(size: u32, cart: impl Fn(u32) -> Option<[Byte; 4]>) -> Vec<MdSh2Window> {
    let mut runs: Vec<MdSh2Window> = Vec::new();
    for address in (SH_CART..SH_CART + CART_WINDOW).step_by(4) {
        let Some(lanes) = cart(address) else {
            break;
        };
        let Byte::Program { offset: first, .. } = lanes[0] else {
            continue;
        };
        let linear = (first..)
            .zip(lanes)
            .all(|(at, lane)| matches!(lane, Byte::Program { offset, .. } if offset == at));
        if !linear || first.checked_add(4).is_none_or(|end| end > size) {
            continue;
        }
        let joined = runs
            .last_mut()
            .filter(|w| w.address + w.len == address && w.offset + w.len == first);
        if let Some(run) = joined {
            run.len += 4;
            continue;
        }
        if runs.len() == MAX_RUNS {
            break;
        }
        runs.push(MdSh2Window {
            store: mars::PROGRAM,
            address,
            offset: first,
            len: 4,
        });
    }
    runs
}

#[test]
fn sh2_windows_follow_banks_and_skip_save_lanes() {
    let program = |offset| Byte::Program { offset, bank: None };
    // Two swapped 16-byte banks, then a longword on the save device. The
    // first 16 bytes of the image repeat far above its end.
    let cart = |address: u32| {
        let at = address - SH_CART;
        Some(if at == 0x20 {
            [Byte::Unbacked; 4]
        } else {
            let base = match at {
                0..0x20 => at ^ 0x10,
                0x20_0000..0x20_0010 => at - 0x20_0000,
                _ => at,
            };
            [0, 1, 2, 3].map(|lane| program(base + lane))
        })
    };
    let sizes = |store: StoreId| match store {
        mars::PROGRAM => 0x30,
        mars::SDRAM => 0x4_0000,
        store if store == mars::BOOT[0] => 0x800,
        store if store == mars::BOOT[1] => 0x400,
        _ => 0,
    };
    let [master, slave] = sh2_maps(false, [SH_SDRAM, SH_CART], sizes, cart);
    let rows = |map: &MdSh2Map| -> Vec<_> {
        let row = |w: &MdSh2Window| (w.store, w.address, w.offset, w.len);
        map.windows.iter().map(row).collect()
    };
    let common = [
        (mars::PROGRAM, SH_CART, 0x10, 0x10),
        (mars::PROGRAM, SH_CART + 0x10, 0, 0x10),
        (mars::PROGRAM, SH_CART + 0x24, 0x24, 0xc),
        (mars::PROGRAM, SH_CART + 0x20_0000, 0, 0x10),
        (mars::SDRAM, SH_SDRAM, 0, 0x4_0000),
    ];
    for (map, chip, size) in [(&master, 0, 0x800), (&slave, 1, 0x400)] {
        let mut expected = vec![(mars::BOOT[chip], 0, 0, size)];
        expected.extend(common);
        let through = expected.clone().into_iter();
        expected
            .extend(through.map(|(store, at, from, len)| (store, at | CACHE_THROUGH, from, len)));
        assert_eq!(rows(map), expected);
    }
    assert_eq!((master.vbr, slave.vbr), (SH_SDRAM, SH_CART));
    // No cartridge on the CD board: only its renumbered adapter stores.
    let sizes =
        |store: StoreId| usize::from(store == S32xCd::adapter_store(mars::SDRAM)) * 0x4_0000;
    let [joint, _] = sh2_maps(true, [0; 2], sizes, |_| None);
    assert_eq!(joint.producer, sh_producer(true, 0));
    assert_eq!(joint.windows.len(), 2);
    assert_eq!(joint.windows[0].store, StoreId(15));
}

/// A trace can prove one consumed lane even when the surrounding bank has
/// since changed. Only invariant CPU-local ranges can fill gaps in sampling.
pub(crate) fn trace_byte(
    board: Board,
    entry: &top_host_api::TraceEntry,
    lane: Option<super::md_evidence::Opcode>,
) -> Option<top_host_api::MdTraceByte> {
    let pc = entry.pc;
    let fixed = match (entry.source, pc) {
        (M68K, 0xe0_0000..=0xff_ffff) => Byte::Storage(mars::WORK, pc & 0xffff),
        (Z80, 0..=0x3fff) => Byte::Storage(mars::SOUND, pc & 0x1fff),
        (SUB_68K, 0..=0x7_ffff) => Byte::Storage(mcd::PRG, pc),
        (SH_MASTER | SH_SLAVE, _) if (0x0600_0000..0x0800_0000).contains(&(pc & !0x2000_0000)) => {
            Byte::Storage(mars::SDRAM, pc & 0x3_ffff)
        }
        _ => lane?.0,
    };
    // The host bus already emits joint IDs, even through the Z80 bridge.
    // SH fetches and the fixed SDRAM fallback still use adapter-local IDs.
    let lane_byte = if board.cd && matches!(entry.source, SH_MASTER | SH_SLAVE) {
        S32xCd::adapter_byte(fixed)
    } else {
        fixed
    };
    let (store, offset) = storage(lane_byte)?;
    Some(top_host_api::MdTraceByte {
        store,
        offset,
        word_view: lane.and_then(|(_, view)| view),
    })
}

#[test]
fn trace_keeps_adapter_vectors_and_backup_cartridge_in_separate_stores() {
    use top_host_api::{MAX_TRACE_BYTES, Time, TraceEntry};
    let board = Board {
        cd: true,
        mars: true,
    };
    let retained = |source, pc, byte| {
        let entry = TraceEntry {
            context: None,
            seq: 0,
            cut: Time::md(0),
            source,
            pc,
            bank: None,
            bytes: [0; MAX_TRACE_BYTES],
            len: 1,
            registers: None,
            snes: None,
        };
        trace_byte(board, &entry, Some((byte, None))).unwrap().store
    };
    assert_eq!(mars::VECTOR, mcd::BACKUP);
    let vector = S32xCd::adapter_byte(Byte::Storage(mars::VECTOR, 4));
    assert_eq!(retained(M68K, 4, vector), StoreId(19));
    assert_eq!(retained(Z80, 0x8004, vector), StoreId(19));
    let backup = Byte::CdBackup(4);
    assert_eq!(retained(Z80, 0x8009, backup), mcd::BACKUP);
    assert_eq!(storage(backup), Some((mcd::BACKUP, 4)));
    assert_eq!(
        retained(SH_MASTER, 4, Byte::Storage(mars::BOOT[0], 4)),
        StoreId(20)
    );
    assert_eq!(retained(SUB_68K, 4, Byte::Storage(mcd::PRG, 4)), mcd::PRG);
}
