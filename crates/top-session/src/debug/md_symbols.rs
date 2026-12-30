// SPDX-License-Identifier: MPL-2.0
//! Stopped CPU windows for MD symbol imports. A scope names storage in one
//! machine installation. RAM names follow the slot across ordinary writes.
//! The host drops imports at discontinuities. No CDL capture is required.
//!
//! 1. Ask the same passive decoders as the CPU listing for every lane. Split
//!    aligned 4 KiB pages until both coordinates advance linearly. This also
//!    handles single-lane SRAM, interleaved words, cell and dot aliases.
//! 2. On the combined board retain the cartridge 32X IDs, translating CD
//!    stores by 32 and assigning producer 5 to the Sub CPU.
//! 3. Named device ports have a separate debugger namespace. No storage
//!    read, evidence claim or disassembly is implied by a port binding.
//!
//! References (model contracts): `crates/top-cart/src/origin.rs:36-165`,
//! `crates/top-mcd/src/word.rs:300-346`, `crates/top-core/src/x32/decode.rs:36-115`,
//! `crates/top-host-api/src/debug/family/md.rs:277-288`.

use crate::{M68K, SH_MASTER, SH_SLAVE, SUB_68K, Z80};
use core::num::NonZeroU8;
use top_core::observe::{MdCartByte as Byte, mars, mcd};
use top_host_api::{
    DebugError, MD_SSP1601, MdProbeExt, SourceId,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::md::{Board, PORTS, Processor};

const IRAM: StoreId = StoreId(65);
const IROM: StoreId = StoreId(66);

// The combined board's CD stores overlap the adapter dictionary. Tag them
// at the bus select, before a bridged Z80 address loses its destination.
pub(crate) fn combined(lane: Byte, cd: bool) -> Byte {
    match lane {
        Byte::CdBackup(offset) => Byte::Storage(StoreId(mcd::BACKUP.0 + 32), offset),
        Byte::Storage(store, offset)
            if cd
                && matches!(
                    store,
                    mcd::BIOS | mcd::PRG | mcd::WORD | mcd::BRAM | mcd::PCM
                ) =>
        {
            Byte::Storage(StoreId(store.0 + 32), offset)
        }
        _ => lane,
    }
}

fn storage(lane: Byte) -> Option<(StoreId, u32)> {
    match lane {
        Byte::Program { offset, .. } => Some((mars::PROGRAM, offset)),
        Byte::Sram(offset) => Some((mars::SRAM, offset)),
        Byte::CdBackup(offset) => Some((mcd::BACKUP, offset)),
        Byte::Storage(store, offset) => Some((store, offset)),
        _ => None,
    }
}

fn descriptor(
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
        M68K => (1, Processor::Main, 0, "m68000"),
        Z80 => (2, Processor::Sound, 1, "z80"),
        SUB_68K if board.cd => (if board.mars { 5 } else { 3 }, Processor::Sub, 7, "m68000"),
        SH_MASTER if board.mars => (3, Processor::Master, 3, "sh2"),
        SH_SLAVE if board.mars => (4, Processor::Slave, 4, "sh2"),
        _ if source == MD_SSP1601.source => (6, Processor::Svp, 6, "ssp1601"),
        _ => return Err(DebugError::InvalidTarget),
    };
    Ok((
        ProducerDescriptor {
            id: ProducerId(id),
            name: cpu.name,
            source: Some(source),
            space: cpu.space,
            unit: if processor == Processor::Svp {
                NonZeroU8::new(2).unwrap()
            } else {
                NonZeroU8::MIN
            },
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
                0..=0x3ff => (IRAM, at * 2),
                0x400..=0xfbff => (mars::PROGRAM, at * 2),
                _ => (IROM, (at - 0xfc00) * 2),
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
    // Only the combined board needs a namespace translation. SH boot
    // and SDRAM belong to the adapter. On the host bus, vector ROM
    // retains its adapter ID and backup RAM has its own cartridge tag.
    let lane_byte = if board.cd && board.mars {
        combined(fixed, !matches!(entry.source, SH_MASTER | SH_SLAVE))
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
    let vector = Byte::Storage(mars::VECTOR, 4);
    assert_eq!(retained(M68K, 4, vector), mars::VECTOR);
    assert_eq!(retained(Z80, 0x8004, vector), mars::VECTOR);
    let backup = Byte::CdBackup(4);
    assert_eq!(retained(Z80, 0x8009, backup), StoreId(45));
    assert_eq!(storage(backup), Some((mcd::BACKUP, 4)));
    assert_eq!(
        retained(SH_MASTER, 4, Byte::Storage(mars::BOOT[0], 4)),
        mars::BOOT[0]
    );
    assert_eq!(
        retained(SUB_68K, 4, Byte::Storage(mcd::PRG, 4)),
        StoreId(42)
    );
}
