// SPDX-License-Identifier: MPL-2.0
//! Synthetic coverage of the native MD memory search Probe.

use super::{fixture, *};
use crate::DebugSession;
use top_host_api::{
    AddressSpace, DebugError, MAX_MEMORY_SEARCH_BYTES, MAX_MEMORY_SEARCH_PAGE,
    MemorySearchComparison as Compare, MemorySearchEndian as Endian, MemorySearchFormat,
    MemorySearchInitial as Initial, MemorySearchRefinement as Refine, MemorySearchRequest,
    MemorySearchRow, MemorySearchSignedness as Signedness, MemorySearchWidth as Width, Probe,
};

const ROM: AddressSpace = AddressSpace(2);
const WORK: AddressSpace = AddressSpace(3);
const SOUND: AddressSpace = AddressSpace(4);
const VRAM: AddressSpace = AddressSpace(5);
const CRAM: AddressSpace = AddressSpace(6);
const VSRAM: AddressSpace = AddressSpace(7);
const SRAM: AddressSpace = AddressSpace(8);

fn machine(fitted_sram: bool) -> DebugSession {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x60fe]); // BRA.S *
    if fitted_sram {
        rom.resize(0x800, 0);
        rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    }
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1))
}

fn request(space: AddressSpace, address: u64, len: usize) -> MemorySearchRequest {
    MemorySearchRequest {
        space,
        address,
        len,
        format: MemorySearchFormat {
            width: Width::Byte,
            endian: Endian::Big,
            signedness: Signedness::Unsigned,
        },
        initial: Initial::Unknown,
    }
}

fn rows(probe: &dyn Probe) -> Vec<MemorySearchRow> {
    probe
        .memory_search_page(0, MAX_MEMORY_SEARCH_PAGE)
        .unwrap()
        .rows
}

fn run_field(session: &mut DebugSession) -> Vec<[i16; 2]> {
    let mut audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone
    );
    audio.frames
}

#[test]
fn full_ram_search_preserves_play_and_slot_bytes() {
    let mut searched = machine(false);
    let mut play = machine(false);
    let mut scan = request(WORK, 0, 65_536);
    scan.format.width = Width::Long;
    let summary = searched.memory_search_start(scan).unwrap();
    assert_eq!(summary.total, 65_533);
    for _ in 0..2 {
        assert_eq!(run_field(&mut searched), run_field(&mut play));
        searched.memory_search_refine(Refine::Unchanged).unwrap();
        assert_eq!(searched.digests(), play.digests());
        assert_eq!(searched.state_hash().unwrap(), play.state_hash().unwrap());
        assert_eq!(
            searched.save_slot("search").unwrap(),
            play.save_slot("search").unwrap()
        );
    }
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = machine(false);
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: WORK,
        address: 0x10,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session.memory_search_start(request).unwrap();
    assert!(session.memory_search_page(0, 1).is_ok());
    assert!(!session.armed());

    let id = session.add_freeze(WORK, 0x10, 1).unwrap();
    assert!(session.armed());
    run_field(&mut session);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn scans_each_writable_physical_space_without_mutation() {
    let mut session = machine(true);
    for space in [WORK, SOUND, VRAM, CRAM, VSRAM, SRAM] {
        let address = session.memory_len(space).unwrap() - 2;
        session.edit_memory(space, address, &[0x02, 0x02]).unwrap();
        let cut = session.cut();
        let hash = session.state_hash().unwrap();
        let epoch = session.system.debug_epoch();
        let writes = session.outside_writes();
        let probe = session.probe().unwrap();
        let summary = probe
            .memory_search_start(MemorySearchRequest {
                initial: Initial::Exact(0x0202),
                format: MemorySearchFormat {
                    width: Width::Word,
                    endian: Endian::Big,
                    signedness: Signedness::Unsigned,
                },
                ..request(space, address, 2)
            })
            .unwrap();
        assert_eq!(summary.cut, cut);
        assert_eq!(summary.space, space);
        assert_eq!(summary.total, 1);
        assert_eq!(
            rows(probe),
            [MemorySearchRow {
                address,
                value: 0x0202
            }]
        );
        assert!(!probe.armed());
        assert_eq!(session.cut(), cut);
        assert_eq!(session.state_hash().unwrap(), hash);
        assert_eq!(session.system.debug_epoch(), epoch);
        assert_eq!(session.outside_writes(), writes);
    }
}

#[test]
fn refinement_uses_the_previous_sample_and_signed_order() {
    let mut session = machine(false);
    session
        .edit_memory(WORK, 7, &[0xff, 0x80, 0x01, 0x05])
        .unwrap();
    let mut scan = request(WORK, 7, 4);
    scan.format.signedness = Signedness::Signed;
    let first = session.memory_search_start(scan).unwrap();
    assert_eq!(first.total, 4);
    assert_eq!(
        rows(&session)[..2],
        [
            MemorySearchRow {
                address: 7,
                value: -1
            },
            MemorySearchRow {
                address: 8,
                value: -128
            },
        ]
    );

    session
        .edit_memory(WORK, 7, &[0x00, 0x7f, 0xff, 0x05])
        .unwrap();
    let changed = session.memory_search_refine(Refine::Changed).unwrap();
    assert_eq!(changed.total, 3);
    assert_ne!(changed.revision, first.revision);

    // From [0, 127, -1], only address 9 increased. Its starting value
    // was 1, so it would be lost if the first sample were used here.
    session.edit_memory(WORK, 7, &[0xff, 0x7f, 0x00]).unwrap();
    assert_eq!(
        session
            .memory_search_refine(Refine::Increased)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        rows(&session),
        [MemorySearchRow {
            address: 9,
            value: 0
        }]
    );
    assert_eq!(
        session
            .memory_search_refine(Refine::Unchanged)
            .unwrap()
            .total,
        1
    );
    session.edit_memory(WORK, 9, &[0xff]).unwrap();
    assert_eq!(
        session
            .memory_search_refine(Refine::Decreased)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        rows(&session),
        [MemorySearchRow {
            address: 9,
            value: -1
        }]
    );
}

#[test]
fn long_searches_decode_both_endiannesses_and_comparison_values() {
    let mut session = machine(false);
    session
        .edit_memory(WORK, 11, &[0xff, 0, 0, 0, 0xff])
        .unwrap();
    let mut scan = request(WORK, 11, 5);
    scan.format.width = Width::Long;
    for (endian, address) in [(Endian::Big, 11), (Endian::Little, 12)] {
        scan.format.endian = endian;
        scan.initial = Initial::Exact(0xff00_0000);
        assert_eq!(session.memory_search_start(scan).unwrap().total, 1);
        assert_eq!(
            rows(&session),
            [MemorySearchRow {
                address,
                value: 0xff00_0000
            }]
        );
    }
    scan.format.signedness = Signedness::Signed;
    scan.initial = Initial::Unknown;
    for (comparison, operand, address) in [
        (Compare::Equal, -0x0100_0000, 12),
        (Compare::NotEqual, -0x0100_0000, 11),
        (Compare::Less, 0, 12),
        (Compare::LessOrEqual, -0x0100_0000, 12),
        (Compare::Greater, 0, 11),
        (Compare::GreaterOrEqual, 255, 11),
    ] {
        assert_eq!(session.memory_search_start(scan).unwrap().total, 2);
        let refined = session
            .memory_search_refine(Refine::Value(comparison, operand))
            .unwrap();
        assert_eq!(refined.total, 1);
        assert_eq!(rows(&session)[0].address, address);
    }
}

#[test]
fn validates_range_page_and_operand_without_replacing_the_search() {
    let mut session = machine(false);
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    let scan = request(WORK, 0, 65_536);
    let summary = session.memory_search_start(scan).unwrap();
    assert_eq!(summary.total, 65_536);
    let last = session
        .memory_search_page(65_535, MAX_MEMORY_SEARCH_PAGE)
        .unwrap();
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0].address, 65_535);
    assert!(
        session
            .memory_search_page(summary.total, 1)
            .unwrap()
            .rows
            .is_empty()
    );
    assert_eq!(
        session.memory_search_page(summary.total + 1, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.memory_search_page(0, 0),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.memory_search_page(0, MAX_MEMORY_SEARCH_PAGE + 1),
        Err(DebugError::InvalidTarget)
    );

    for invalid in [
        request(ROM, 0, 1),
        request(crate::M68K_SPACE, 0, 1),
        request(crate::Z80_SPACE, 0, 1),
        request(AddressSpace(u32::MAX), 0, 1),
        request(WORK, u64::MAX, 1),
        request(WORK, 65_535, 2),
        request(WORK, 0, 0),
        request(WORK, 0, MAX_MEMORY_SEARCH_BYTES + 1),
        MemorySearchRequest {
            initial: Initial::Exact(-1),
            ..scan
        },
        MemorySearchRequest {
            initial: Initial::Exact(256),
            ..scan
        },
    ] {
        assert_eq!(
            session.memory_search_start(invalid),
            Err(DebugError::InvalidTarget)
        );
    }
    assert_eq!(
        session.memory_search_start(request(SRAM, 0, 1)),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.memory_search_refine(Refine::Value(Compare::Equal, 256)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.memory_search_page(0, 1).unwrap().summary, summary);

    session.edit_memory(WORK, 0, &[0; 4]).unwrap();
    let empty = session
        .memory_search_start(MemorySearchRequest {
            initial: Initial::Exact(5),
            ..request(WORK, 0, 4)
        })
        .unwrap();
    assert_eq!(empty.total, 0);
    session.edit_memory(WORK, 0, &[5; 4]).unwrap();
    assert_eq!(
        session.memory_search_refine(Refine::Changed).unwrap().total,
        empty.total
    );
    assert!(rows(&session).is_empty());
}

#[test]
fn result_freeze_rechecks_revision_cut_and_bytes_then_uses_normal_admission() {
    let mut session = machine(false);
    session.edit_memory(WORK, 3, &[0x55, 0x56, 0x57]).unwrap();
    let mut scan = request(WORK, 3, 3);
    scan.format.width = Width::Word;
    scan.format.endian = Endian::Little;
    scan.initial = Initial::Exact(0x5655);
    let stale = session.memory_search_start(scan).unwrap();
    let latest = session.memory_search_refine(Refine::Unchanged).unwrap();
    assert_eq!(
        session.freeze_memory_search_result(&stale.revision, 3),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.freeze_memory_search_result(&latest.revision, 4),
        Err(DebugError::InvalidTarget)
    );

    session.edit_memory(WORK, 3, &[0x22]).unwrap();
    assert_eq!(
        session.freeze_memory_search_result(&latest.revision, 3),
        Err(DebugError::Unavailable)
    );
    assert!(session.freezes().is_empty());
    let latest = session.memory_search_refine(Refine::Changed).unwrap();
    let previous_writes = session.outside_writes();
    let id = session
        .freeze_memory_search_result(&latest.revision, 3)
        .unwrap();
    let freezes = session.freezes();
    assert_eq!(freezes.len(), 1);
    assert_eq!(freezes[0].id, id);
    assert_eq!(freezes[0].space, WORK);
    assert_eq!(freezes[0].address, 3);
    assert_eq!(freezes[0].bytes, [0x22, 0x56]);
    assert_eq!(session.outside_writes(), previous_writes);

    session.edit_memory(WORK, 3, &[0xff, 0xff]).unwrap();
    assert_eq!(
        session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sink {
                    first: 0,
                    frames: Vec::new()
                },
                effects: &mut Effects,
            }
        ),
        RunOutcome::FrameDone
    );
    let mut bytes = [0; 2];
    session.peek(WORK, 3, &mut bytes).unwrap();
    assert_eq!(bytes, [0x22, 0x56]);
    assert_eq!(
        session.freeze_memory_search_result(&latest.revision, 3),
        Err(DebugError::Unavailable)
    );
    session.clear_freezes().unwrap();
    session.add_freeze(VRAM, 0, 65_536).unwrap();
    let latest = session
        .memory_search_start(MemorySearchRequest {
            initial: Initial::Unknown,
            ..scan
        })
        .unwrap();
    assert_eq!(
        session.freeze_memory_search_result(&latest.revision, 3),
        Err(DebugError::QueueFull)
    );
}

#[test]
fn clearing_loading_rewinding_reset_and_integrity_discard_search_results() {
    let mut session = machine(false);
    let scan = request(WORK, 0, 1);
    let first = session.memory_search_start(scan).unwrap();
    session.memory_search_clear().unwrap();
    assert_eq!(
        session.memory_search_refine(Refine::Changed),
        Err(DebugError::Unavailable)
    );
    let mut second_session = machine(false);
    second_session.memory_search_start(scan).unwrap();
    assert_eq!(
        second_session.freeze_memory_search_result(&first.revision, 0),
        Err(DebugError::Unavailable)
    );
    session.memory_search_start(scan).unwrap();
    run_field(&mut session);
    assert!(session.memory_search_page(0, 1).is_ok());
    let saved = session.save_slot("memory-search").unwrap();
    session.load_slot(&saved).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );

    session.enable_rewind(64 * 1024 * 1024);
    session.capture_rewind().unwrap();
    session.memory_search_start(scan).unwrap();
    run_field(&mut session);
    session.capture_rewind().unwrap();
    session.rewind(1).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );

    session.memory_search_start(scan).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    let latest = session.memory_search_start(scan).unwrap();
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.memory_search_start(scan), Err(DebugError::Refused));
    assert_eq!(
        session.memory_search_refine(Refine::Unchanged),
        Err(DebugError::Refused)
    );
    assert_eq!(session.memory_search_page(0, 1), Err(DebugError::Refused));
    assert_eq!(session.memory_search_clear(), Err(DebugError::Refused));
    assert_eq!(
        session.freeze_memory_search_result(&latest.revision, 0),
        Err(DebugError::Refused)
    );
    session.set_integrity_mode(false).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );

    let mut pbc = pbc_battery();
    assert_eq!(pbc.memory_search_start(scan), Err(DebugError::Unsupported));
    assert_eq!(
        pbc.memory_search_refine(Refine::Unchanged),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.memory_search_page(0, 1), Err(DebugError::Unsupported));
    assert_eq!(pbc.memory_search_clear(), Err(DebugError::Unsupported));
    assert_eq!(
        pbc.freeze_memory_search_result(&latest.revision, 0),
        Err(DebugError::Unsupported)
    );
}
