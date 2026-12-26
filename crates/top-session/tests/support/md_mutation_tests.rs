// SPDX-License-Identifier: MPL-2.0
//! B6a admitted memory edits, bounded transcript & undo/redo
//! (docs/debug-mutation.md §§7.2, 7.4).
use super::{fixture, *};
use crate::{DebugSession, M68K, M68K_SPACE, Z80_SPACE};
use top_host_api::{
    AddressSpace, DebugError, MutationChange, MutationOrigin, Probe, Rule, RuleSelector, StepUnit,
    TranscriptView, WriterOrigin,
};

const ROM_SP: AddressSpace = AddressSpace(2);
const WORK_RAM_SP: AddressSpace = AddressSpace(3);
const Z80_RAM_SP: AddressSpace = AddressSpace(4);
const VRAM_SP: AddressSpace = AddressSpace(5);
const CRAM_SP: AddressSpace = AddressSpace(6);
const VSRAM_SP: AddressSpace = AddressSpace(7);
const SRAM_SP: AddressSpace = AddressSpace(8);

fn bra_rom(extra_words: &[u16]) -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, extra_words);
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

fn debug_session(rom: &[u8], id: u64) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, id))
}

fn peek(session: &DebugSession, space: AddressSpace, address: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    session.peek(space, address, &mut out).unwrap();
    out
}

fn flipped(session: &DebugSession, space: AddressSpace, address: u64, len: usize) -> Vec<u8> {
    peek(session, space, address, len)
        .iter()
        .map(|b| b ^ 0xff)
        .collect()
}

fn hash(session: &mut DebugSession) -> top_core::StateHash {
    let (mut scratch, mut cache) = session.system.hash_tools();
    session.system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Destructure a memory change (B6a entries are memory-only).
fn mem(change: &MutationChange) -> (AddressSpace, u64, &[u8], &[u8]) {
    let MutationChange::Memory {
        space,
        address,
        before,
        after,
    } = change
    else {
        panic!("expected a memory change, got {change:?}");
    };
    (*space, *address, before, after)
}

fn transcript(session: &DebugSession) -> TranscriptView {
    session.mutation_transcript().expect("transcript kept")
}

fn counts(session: &DebugSession) -> (u64, u64, usize) {
    (
        session.system.debug_epoch(),
        session.outside_writes(),
        transcript(session).entries.len(),
    )
}

fn frame(session: &mut DebugSession, audio: &mut Sink) -> RunOutcome {
    session.run_frame(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

#[test]
fn physical_pokes_land_through_barrier_and_account_once() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let hash0 = hash(&mut session);
    for (space, offset) in [(WORK_RAM_SP, 0x10u64), (Z80_RAM_SP, 0x30), (VRAM_SP, 0x20)] {
        let before = counts(&session);
        let bytes = flipped(&session, space, offset, 2);
        session.edit_memory(space, offset, &bytes).unwrap();
        assert_eq!(peek(&session, space, offset, 2), bytes);
        let after = counts(&session);
        assert_eq!(after.0, before.0 + 1, "epoch moves once per transaction");
        assert_eq!(after.1, before.1 + 1, "outside_writes moves once");
        assert_eq!(after.2, before.2 + 1);
    }
    assert_ne!(hash(&mut session), hash0, "state hash sees the pokes");
    let view = transcript(&session);
    let last = view.entries.last().unwrap();
    assert_eq!(last.origin, MutationOrigin::UserEdit);
    assert_eq!(last.cut, session.cut());
    assert_eq!(last.epoch, session.system.debug_epoch());
    assert_eq!(last.changes.len(), 1);
    let (space, address, before, after) = mem(&last.changes[0]);
    assert_eq!(space, VRAM_SP);
    assert_eq!(address, 0x20);
    assert_eq!(after.len(), 2);
    assert_ne!(before, after);
    assert!(view.can_undo);
    assert!(!view.can_redo);
}

#[test]
fn cram_and_vsram_masking_and_mirrors() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    // CRAM word poke masks & 0x0eee and updates the palette mirror.
    session.edit_memory(CRAM_SP, 0, &[0xff, 0xff]).unwrap();
    assert_eq!(peek(&session, CRAM_SP, 0, 2), [0x0e, 0xee]);
    assert_eq!(session.system.debug_palette_word(0), Some(0x0eee));
    // Masked-identical word (bits outside the mask set) is a no-op.
    let before = counts(&session);
    session.edit_memory(CRAM_SP, 0, &[0xfe, 0xff]).unwrap();
    assert_eq!(counts(&session), before);
    // Single-byte poke assembles the big-endian word, then masks.
    session.edit_memory(CRAM_SP, 1, &[0x12]).unwrap();
    assert_eq!(peek(&session, CRAM_SP, 0, 2), [0x0e, 0x02]);
    assert_eq!(session.system.debug_palette_word(0), Some(0x0e02));
    // Fully identical bytes are a no-op too.
    let before = counts(&session);
    session.edit_memory(CRAM_SP, 0, &[0x0e, 0x02]).unwrap();
    assert_eq!(counts(&session), before);

    // VSRAM masks & 0x03ff: 0xfc00 bits can never be created.
    session.edit_memory(VSRAM_SP, 0, &[0xff, 0xff]).unwrap();
    assert_eq!(peek(&session, VSRAM_SP, 0, 2), [0x03, 0xff]);
    // A poke differing only in masked-out bits is a no-op.
    let before = counts(&session);
    session.edit_memory(VSRAM_SP, 0, &[0xff, 0xff]).unwrap();
    assert_eq!(counts(&session), before);
    // Non-zero low bits survive a neighbour-byte poke.
    session.edit_memory(VSRAM_SP, 2, &[0x02, 0xab]).unwrap();
    assert_eq!(peek(&session, VSRAM_SP, 2, 2), [0x02, 0xab]);
    session.edit_memory(VSRAM_SP, 3, &[0xcd]).unwrap();
    assert_eq!(peek(&session, VSRAM_SP, 2, 2), [0x02, 0xcd]);
    // VSRAM words count once per batch even across two words.
    let before = counts(&session);
    session
        .edit_memory(VSRAM_SP, 4, &[0x01, 0x02, 0x03, 0x04])
        .unwrap();
    let after = counts(&session);
    assert_eq!(after.0, before.0 + 1);
    assert_eq!(after.1, before.1 + 1);
}

#[test]
fn sram_fitted_poke_and_absent_unavailable() {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x60fe]);
    while rom.len() < 0x800 {
        rom.push(0);
    }
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut fitted = debug_session(&rom, 1);
    assert!(fitted.system.debug_cart_sram().is_some());
    let bytes = flipped(&fitted, SRAM_SP, 0, 1);
    fitted.edit_memory(SRAM_SP, 0, &bytes).unwrap();
    assert_eq!(peek(&fitted, SRAM_SP, 0, 1), bytes);

    let mut absent = debug_session(&bra_rom(&[]), 2);
    assert!(absent.system.debug_cart_sram().is_none());
    let before = counts(&absent);
    assert_eq!(
        absent.edit_memory(SRAM_SP, 0, &[1]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(counts(&absent), before);
}

#[test]
fn logical_pokes_resolve_to_ram_and_refusals_are_atomic() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    // M68K mirrors & 0xffff land on the same work-RAM byte.
    let v = flipped(&session, WORK_RAM_SP, 0x10, 1)[0];
    session.edit_memory(M68K_SPACE, 0xff_0010, &[v]).unwrap();
    assert_eq!(session.system.work_ram()[0x10], v);
    let v2 = v ^ 0x55;
    session.edit_memory(M68K_SPACE, 0xe0_0010, &[v2]).unwrap();
    assert_eq!(session.system.work_ram()[0x10], v2);
    // Z80 mirrors & 0x1fff land on the same sound-RAM byte.
    let v = flipped(&session, Z80_RAM_SP, 0x10, 1)[0];
    session.edit_memory(Z80_SPACE, 0x10, &[v]).unwrap();
    assert_eq!(session.system.sound_ram()[0x10], v);
    session.edit_memory(Z80_SPACE, 0x2010, &[v ^ 0x33]).unwrap();
    assert_eq!(session.system.sound_ram()[0x10], v ^ 0x33);

    let refusals: [(AddressSpace, u64, DebugError); 6] = [
        (ROM_SP, 0, DebugError::Refused),
        (M68K_SPACE, 0x100, DebugError::Refused), // cartridge ROM image
        (M68K_SPACE, 0xc0_0000, DebugError::Refused), // VDP data port
        (M68K_SPACE, 0xa1_0004, DebugError::Refused), // I/O port
        (M68K_SPACE, 0x40_0000, DebugError::Unavailable), // float region
        (Z80_SPACE, 0x4000, DebugError::Refused), // YM port
    ];
    for (space, address, expected) in refusals {
        let before = counts(&session);
        let work_before = session.system.work_ram().to_vec();
        let sound_before = session.system.sound_ram().to_vec();
        assert_eq!(
            session.edit_memory(space, address, &[0x5a, 0xa5]),
            Err(expected),
            "space {space:?} address {address:#x}"
        );
        assert_eq!(counts(&session), before, "nothing accounted");
        assert_eq!(session.system.work_ram(), work_before.as_slice());
        assert_eq!(session.system.sound_ram(), sound_before.as_slice());
    }
    // Out-of-range physical poke.
    assert_eq!(
        session.edit_memory(WORK_RAM_SP, 0x1_0000, &[1]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.edit_memory(CRAM_SP, 128, &[1]),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn guest_reads_logical_poke_after_resume() {
    // MOVE.B $FF0000.L,$FF0002.L ; BRA.S *
    let rom = bra_rom(&[0x13f9, 0x00ff, 0x0000, 0x00ff, 0x0002]);
    let mut session = debug_session(&rom, 1);
    session.edit_memory(M68K_SPACE, 0xff_0000, &[0xab]).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(session.system.work_ram()[2], 0xab);
}

#[test]
fn noop_rule_mixed_batch_moves_counts_at_most_once() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let current = peek(&session, WORK_RAM_SP, 0x40, 2);
    let before = counts(&session);
    session.edit_memory(WORK_RAM_SP, 0x40, &current).unwrap();
    assert_eq!(counts(&session), before);
    // One real + one no-op byte in one call: a single entry, one epoch.
    let mut mixed = current.clone();
    mixed[1] ^= 0xff;
    session.edit_memory(WORK_RAM_SP, 0x40, &mixed).unwrap();
    let after = counts(&session);
    assert_eq!(after.0, before.0 + 1);
    assert_eq!(after.1, before.1 + 1);
    assert_eq!(after.2, before.2 + 1);
    let entry = transcript(&session).entries.last().unwrap().clone();
    assert_eq!(entry.changes.len(), 1);
    let (_, address, before, after) = mem(&entry.changes[0]);
    assert_eq!(address, 0x41);
    assert_eq!(before, [current[1]]);
    assert_eq!(after, [mixed[1]]);
    // Oversized single transaction.
    let before = counts(&session);
    assert_eq!(
        session.edit_memory(WORK_RAM_SP, 0, &vec![0xff; 4097]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(counts(&session), before);
}

#[test]
fn integrity_gate_refuses_every_path_untouched() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    session.edit_memory(WORK_RAM_SP, 0x50, &[7]).unwrap();
    let before = counts(&session);
    session.integrity_gate.forced = true;
    assert_eq!(
        session.edit_memory(WORK_RAM_SP, 0x50, &[9]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write(WORK_RAM_SP, 0x50, 3, 0x1234, session.cut()),
        Err(DebugError::Refused)
    );
    assert_eq!(session.undo_mutation(), Err(DebugError::Refused));
    assert_eq!(counts(&session), before);
    assert_eq!(session.system.work_ram()[0x50], 7);
    session.integrity_gate.forced = false;
}

#[test]
fn changing_poke_cancels_armed_step_noop_does_not() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    session
        .step(StepUnit::Instruction { master: M68K })
        .unwrap();
    assert!(session.staging.debug.step_pending());
    let cur = peek(&session, WORK_RAM_SP, 0x60, 1);
    session.edit_memory(WORK_RAM_SP, 0x60, &cur).unwrap();
    assert!(session.staging.debug.step_pending(), "no-op keeps the step");
    session
        .edit_memory(WORK_RAM_SP, 0x60, &[cur[0] ^ 0xff])
        .unwrap();
    assert!(
        !session.staging.debug.step_pending(),
        "changing poke cancels the armed step"
    );
}

#[test]
fn transcript_undo_redo_head_and_stale_rules() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let hash0 = hash(&mut session);
    let original = peek(&session, WORK_RAM_SP, 0x70, 2);
    let poked = [original[0] ^ 0xff, original[1] ^ 0x0f];
    session.edit_memory(WORK_RAM_SP, 0x70, &poked).unwrap();
    let hash1 = hash(&mut session);
    let view = transcript(&session);
    assert_eq!(view.entries.len(), 1);
    assert_eq!(view.entries[0].seq, 1);
    let (_, _, before, after) = mem(&view.entries[0].changes[0]);
    assert_eq!(before, original.as_slice());
    assert_eq!(after, poked.as_slice());

    session.undo_mutation().unwrap();
    assert_eq!(peek(&session, WORK_RAM_SP, 0x70, 2), original);
    assert_eq!(hash(&mut session), hash0);
    let view = transcript(&session);
    assert_eq!(view.entries.len(), 2, "undo appends, never rewrites");
    assert_eq!(view.entries[1].origin, MutationOrigin::UserEdit);
    assert!(!view.can_undo);
    assert!(view.can_redo);

    session.redo_mutation().unwrap();
    assert_eq!(peek(&session, WORK_RAM_SP, 0x70, 2), poked);
    assert_eq!(hash(&mut session), hash1);
    let view = transcript(&session);
    assert!(view.can_undo);
    assert!(!view.can_redo);

    // A forward run makes the head stale.
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let before = counts(&session);
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(counts(&session), before);
    assert_eq!(peek(&session, WORK_RAM_SP, 0x70, 2), poked);

    // A second normal poke clears any redo path.
    let mut session = debug_session(&bra_rom(&[]), 2);
    session.edit_memory(WORK_RAM_SP, 0x70, &[1]).unwrap();
    session.undo_mutation().unwrap();
    assert!(transcript(&session).can_redo);
    session.edit_memory(WORK_RAM_SP, 0x71, &[2]).unwrap();
    let view = transcript(&session);
    assert!(!view.can_redo);
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
}

#[test]
fn transcript_caps_evict_oldest_with_exact_counters() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    for _ in 0..1030 {
        let cur = peek(&session, WORK_RAM_SP, 0x80, 1)[0];
        session.edit_memory(WORK_RAM_SP, 0x80, &[cur ^ 1]).unwrap();
    }
    let view = transcript(&session);
    assert_eq!(view.entries.len(), 1024);
    assert_eq!(view.lost_entries, 6);
    assert_eq!(view.lost_bytes, 12, "one byte weighs 2 (before+after)");
    assert_eq!(view.entries[0].seq, 7);
    assert!(view.can_undo, "newest entry is never evicted");

    // Payload cap: 4096-byte entries weigh 8192 each; 256 KiB holds 32.
    let mut session = debug_session(&bra_rom(&[]), 2);
    for i in 0..34 {
        let fill = if i % 2 == 0 { 0xaa } else { 0x55 };
        session
            .edit_memory(WORK_RAM_SP, 0, &vec![fill; 4096])
            .unwrap();
    }
    let view = transcript(&session);
    assert_eq!(view.entries.len(), 32);
    assert_eq!(view.lost_entries, 2);
    assert_eq!(view.lost_bytes, 2 * 2 * 4096);
}

#[test]
fn gdb_write_at_cut_only_and_lane_order() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let cut = session.cut();
    assert!(cut.edge > 0);
    // at < cut refused, at > cut invalid.
    assert_eq!(
        session.write(WORK_RAM_SP, 0, 3, 0x1234, Time::md(cut.edge - 1)),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write(WORK_RAM_SP, 0, 3, 0x1234, Time::md(cut.edge + 1)),
        Err(DebugError::InvalidTarget)
    );
    // Word write, big-endian outside VRAM.
    session.write(WORK_RAM_SP, 0x90, 3, 0x1234, cut).unwrap();
    assert_eq!(peek(&session, WORK_RAM_SP, 0x90, 2), [0x12, 0x34]);
    assert_eq!(
        session.write(WORK_RAM_SP, 0x90, 3, 0x1_0000, cut),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(peek(&session, WORK_RAM_SP, 0x90, 2), [0x12, 0x34]);
    let entry = transcript(&session).entries.last().unwrap().clone();
    assert_eq!(entry.origin, MutationOrigin::GdbWrite);
    // Low lane only carries the low byte.
    session.write(WORK_RAM_SP, 0x92, 1, 0x1ab, cut).unwrap();
    assert_eq!(peek(&session, WORK_RAM_SP, 0x92, 1), [0xab]);
    // VRAM lanes are low-byte-first.
    session.write(VRAM_SP, 0x40, 3, 0x1234, cut).unwrap();
    assert_eq!(peek(&session, VRAM_SP, 0x40, 2), [0x34, 0x12]);
    // CRAM word writes mask.
    session.write(CRAM_SP, 2, 3, 0x0fff, cut).unwrap();
    assert_eq!(peek(&session, CRAM_SP, 2, 2), [0x0e, 0xee]);
}

#[test]
fn gdb_write_bytes_atomic_multibyte_and_refusal() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let cut = session.cut();
    assert!(cut.edge > 0);
    // Past and future timestamps refuse atomically.
    assert_eq!(
        session.write_bytes(
            M68K_SPACE,
            0x00ff_00a0,
            &[1, 2, 3, 4],
            Time::md(cut.edge - 1)
        ),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write_bytes(
            M68K_SPACE,
            0x00ff_00a0,
            &[1, 2, 3, 4],
            Time::md(cut.edge + 1)
        ),
        Err(DebugError::InvalidTarget)
    );
    let before = counts(&session);
    // Multi-byte write lands as one GdbWrite transaction.
    let payload = [0xde, 0xad, 0xbe, 0xef];
    session
        .write_bytes(M68K_SPACE, 0x00ff_00a0, &payload, cut)
        .unwrap();
    assert_eq!(peek(&session, M68K_SPACE, 0x00ff_00a0, 4), payload);
    let after = counts(&session);
    assert_eq!(after.0, before.0 + 1);
    assert_eq!(after.1, before.1 + 1);
    assert_eq!(after.2, before.2 + 1);
    let entry = transcript(&session).entries.last().unwrap().clone();
    assert_eq!(entry.origin, MutationOrigin::GdbWrite);
    // ROM, MMIO, and mid-batch out-of-range refusals leave RAM untouched.
    let tail_before = peek(&session, M68K_SPACE, 0x00ff_fffe, 2);
    assert_eq!(
        session.write_bytes(M68K_SPACE, 0x0000_0100, &[0x11, 0x22], cut),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write_bytes(M68K_SPACE, 0x00c0_0000, &[0x11, 0x22], cut),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write_bytes(M68K_SPACE, 0x00ff_fffe, &[0xaa, 0xbb, 0xcc], cut),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(peek(&session, M68K_SPACE, 0x00ff_fffe, 2), tail_before);
    assert_eq!(counts(&session), after);
    // Integrity gate refuses untouched.
    session.integrity_gate.forced = true;
    assert_eq!(
        session.write_bytes(M68K_SPACE, 0x00ff_00a0, &[0, 0, 0, 0], cut),
        Err(DebugError::Refused)
    );
    session.integrity_gate.forced = false;
    assert_eq!(peek(&session, M68K_SPACE, 0x00ff_00a0, 4), payload);
    assert_eq!(counts(&session), after);
}

#[test]
fn last_writer_is_never_forged_by_a_poke() {
    // Guest stores $42 to $FF0010 in a loop.
    let rom = bra_rom(&[0x13fc, 0x0042, 0x00ff, 0x0010]);
    let mut session = debug_session(&rom, 1);
    session.set_last_writer_tracking(true).unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let before = session.last_writer(WORK_RAM_SP, 0x10).unwrap();
    let top_host_api::LastWriter::Covered { write, .. } = &before else {
        panic!("guest write covered: {before:?}");
    };
    assert!(matches!(write.origin, WriterOrigin::Instruction { .. }));
    assert_eq!(write.value, 0x42);
    session.edit_memory(WORK_RAM_SP, 0x10, &[0x99]).unwrap();
    let after = session.last_writer(WORK_RAM_SP, 0x10).unwrap();
    assert_eq!(after, before, "poke must not enter the writer journal");
}

#[test]
fn poking_prefetch_window_refills_ir_ird_irc() {
    // Reset vector PC = $FFFFFC: the power-on cut is the reachable
    // Boundary x Running park (au = 0, so pc = $FFFFFC). Poking the
    // whole 4-byte window there must refill ir/ird/irc, and the reset
    // entry then jumps to the poked code at $FFFFFC.
    let mut rom = vec![0u8; 0x400];
    rom[0..4].copy_from_slice(&0x00ff_fff0u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x00ff_fffcu32.to_be_bytes());
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    let mut session = debug_session(&rom, 1);
    assert_eq!(session.system.main_debug_pc(), 0xff_fffc);
    // $FFFFFC: MOVEQ #1,D0 ; $FFFFFE: BRA.S * (loops to itself).
    // The window bytes land in work RAM at the reset PC; the refill
    // triple itself is unit-tested on the engine (Boundary x Running
    // is not a park the session run loop exposes).
    session
        .edit_memory(WORK_RAM_SP, 0xfffc, &[0x70, 0x01, 0x60, 0xfe])
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(
        session.system.main_registers().d[0],
        1,
        "resumed execution runs the poked opcode at $FFFFFC"
    );
}

#[test]
fn shared_edge_opcode_edits_reuse_only_compatible_first_fetches() {
    // MOVEA.L #$ff0101,A0 ; JMP $ff1000. The NOP in work RAM ends
    // on the edge where the instruction at $ff1002 starts.
    let rom = bra_rom(&[0x207c, 0x00ff, 0x0101, 0x4ef9, 0x00ff, 0x1000]);
    for (old, new, accepted, expected_d3) in [
        (0x7601_u16, 0x7605_u16, true, 5), // MOVEQ #1,D3 -> MOVEQ #5,D3
        (0x7601, 0x4e71, true, 0),         // NOP discards the staged result
        (0x7601, 0x1220, false, 1),        // incompatible replacement
        (0x1220, 0x7605, false, 0),        // MOVE.B -(A0),D1 already decremented A0
    ] {
        let mut session = debug_session(&rom, 1);
        let [hi, lo] = old.to_be_bytes();
        session
            .edit_memory(WORK_RAM_SP, 0x1000, &[0x4e, 0x71, hi, lo, 0x60, 0xfe])
            .unwrap();
        session.edit_memory(WORK_RAM_SP, 0x100, &[0x42]).unwrap();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        for pc in [0xff_1002, 0xff_1004] {
            session
                .set_rule(Rule {
                    source: M68K,
                    selector: RuleSelector::Instruction { pc },
                })
                .unwrap();
        }
        let RunOutcome::Stopped(stop) = frame(&mut session, &mut audio) else {
            panic!("missing shared-edge stop");
        };
        assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
        assert!(!stop.stops[0].pending);
        assert_eq!(session.system.main_debug_pc(), 0xff_1002);
        let a0 = if old == 0x1220 { 0xff_0100 } else { 0xff_0101 };
        assert_eq!(session.system.main_registers().a[0], a0);
        let before = (counts(&session), hash(&mut session));
        let edit = session.edit_memory(WORK_RAM_SP, 0x1002, &new.to_be_bytes());
        if accepted {
            edit.unwrap();
            assert_eq!(peek(&session, M68K_SPACE, 0xff_1002, 2), new.to_be_bytes());
        } else {
            assert_eq!(edit, Err(DebugError::Unavailable));
            // Logical mirror, with an unrelated leading byte. Neither the
            // physical edit nor the GDB write may leave a partial change.
            assert_eq!(
                session.write_bytes(M68K_SPACE, 0xe0_1001, &[0, 0x4e, 0x75], stop.cut),
                Err(DebugError::Unavailable)
            );
            session.edit_memory(WORK_RAM_SP, 0x1002, &[hi, lo]).unwrap();
            assert_eq!(peek(&session, WORK_RAM_SP, 0x1001, 3), [0x71, hi, lo]);
            assert_eq!((counts(&session), hash(&mut session)), before);
            assert_eq!(session.cut(), stop.cut);
        }
        assert!(matches!(
            frame(&mut session, &mut audio),
            RunOutcome::Stopped(_)
        ));
        assert_eq!(session.system.main_debug_pc(), 0xff_1004);
        let regs = session.system.main_registers();
        assert_eq!(regs.d[3], expected_d3);
        assert_eq!(regs.a[0], a0);
        if old == 0x1220 {
            assert_eq!(regs.d[1] & 0xff, 0x42);
        }
    }
}

#[test]
fn shared_edge_opcode_edit_follows_the_mapped_sram_lane() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xa1_30f1, 1, false); // Enable both SRAM lanes.
    fixture::emit(&mut rom, &[0x4ef9, 0x0020, 0]); // JMP $200000
    rom.resize(0x800, 0);
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut session = debug_session(&rom, 1);
    // NOP / MOVEQ #1,D3 / BRA.S *
    session
        .edit_memory(SRAM_SP, 0, &[0x4e, 0x71, 0x76, 1, 0x60, 0xfe])
        .unwrap();
    for pc in [0x20_0002, 0x20_0004] {
        session
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc },
            })
            .unwrap();
    }
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let RunOutcome::Stopped(stop) = frame(&mut session, &mut audio) else {
        panic!("missing SRAM breakpoint");
    };
    assert!(!stop.stops[0].pending);
    session.edit_memory(SRAM_SP, 3, &[5]).unwrap();
    assert_eq!(peek(&session, M68K_SPACE, 0x20_0002, 2), [0x76, 5]);
    assert!(matches!(
        frame(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(session.system.main_debug_pc(), 0x20_0004);
    assert_eq!(session.system.main_registers().d[3], 5);
}

#[test]
fn z80_shared_edge_patch_reaches_the_outstanding_opcode_read() {
    // LD A,7 / LD ($1000),A / INC A / LD ($1001),A / HALT.
    let mut rom = fixture::header();
    fixture::sound_boot(
        &mut rom,
        &[0x3e, 7, 0x32, 0, 0x10, 0x3c, 0x32, 1, 0x10, 0x76],
    );
    fixture::emit(&mut rom, &[0x60fe]);
    let mut session = debug_session(&rom, 1);
    for pc in [5, 9] {
        session
            .set_rule(Rule {
                source: crate::Z80,
                selector: RuleSelector::Instruction { pc },
            })
            .unwrap();
    }
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let RunOutcome::Stopped(stop) = frame(&mut session, &mut audio) else {
        panic!("missing Z80 breakpoint");
    };
    assert!(!stop.stops[0].pending);
    assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
    assert_eq!(peek(&session, Z80_RAM_SP, 0x1000, 1), [7]);
    // DEC A through the sound RAM mirror.
    session
        .write_bytes(Z80_SPACE, 0x2005, &[0x3d], stop.cut)
        .unwrap();
    assert!(matches!(
        frame(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(peek(&session, Z80_RAM_SP, 0x1000, 2), [7, 6]);
}

fn z80_store_stop(program: &[u8]) -> (DebugSession, Sink) {
    use top_host_api::{AccessKind, AccessPhase, AccessSpace, RuleAction};

    let mut rom = fixture::header();
    fixture::sound_boot(&mut rom, program);
    fixture::emit(&mut rom, &[0x60fe]);
    let mut session = debug_session(&rom, 1);
    session
        .set_rule(Rule {
            source: crate::Z80,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(Z80_SPACE),
                addresses: 0x1000..=0x1000,
                kind: AccessKind::Write,
                lanes: 1,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert!(matches!(
        frame(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(session.location(crate::Z80).unwrap().pc, 3);
    assert_eq!(peek(&session, Z80_RAM_SP, 0x1000, 2), [0x34, 0]);
    (session, audio)
}

#[test]
fn z80_rejects_a_patch_between_the_two_writes_of_one_instruction() {
    // LD HL,$1234 / LD ($1000),HL / HALT.
    let (mut session, mut audio) = z80_store_stop(&[0x21, 0x34, 0x12, 0x22, 0, 0x10, 0x76]);
    let before = (counts(&session), hash(&mut session));
    assert_eq!(
        session.edit_memory(Z80_RAM_SP, 2, &[0, 0]),
        Err(DebugError::Unavailable)
    );
    // Both address bytes have already been sampled. A mirror of just
    // the operand is as much a patch as changing the first opcode.
    assert_eq!(
        session.edit_memory(Z80_SPACE, 0x2004, &[1, 0x11]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(peek(&session, Z80_RAM_SP, 3, 3), [0x22, 0, 0x10]);
    assert_eq!((counts(&session), hash(&mut session)), before);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, Z80_RAM_SP, 0x1000, 2), [0x34, 0x12]);
}

#[test]
fn z80_rejects_consumed_opcode_and_address_bytes_after_a_prefix() {
    // LD BC,$1234 / LD ($1000),BC / HALT. ED 43 is a two-byte opcode.
    let (mut session, mut audio) = z80_store_stop(&[1, 0x34, 0x12, 0xed, 0x43, 0, 0x10, 0x76]);
    let cut = session.cut();
    let before = (counts(&session), hash(&mut session));
    for at in 3..7 {
        assert_eq!(
            session.write_bytes(Z80_SPACE, 0x2000 + at, &[0xff], cut),
            Err(DebugError::Unavailable)
        );
    }
    assert_eq!((counts(&session), hash(&mut session)), before);
    // The following byte remains editable.
    session.edit_memory(Z80_RAM_SP, 7, &[0, 0x76]).unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, Z80_RAM_SP, 0x1000, 2), [0x34, 0x12]);
}

#[test]
fn aliased_window_park_unrelated_poke_succeeds() {
    // MOVE.W #$0100,$A11100.L (assert Z80 bus request) ;
    // MOVE.W #$0100,$A11200.L (release Z80 reset) ; poll busack;
    // MOVE.B #$60,$A03FFE.L; MOVE.B #$FE,$A03FFF.L; JMP $A03FFE.L
    let rom = bra_rom(&[
        0x33fc, 0x0100, 0x00a1, 0x1100, 0x33fc, 0x0100, 0x00a1, 0x1200, 0x3039, 0x00a1, 0x1100,
        0x0800, 0x0008, 0x66f4, 0x13fc, 0x0060, 0x00a0, 0x3ffe, 0x13fc, 0x00fe, 0x00a0, 0x3fff,
        0x4ef9, 0x00a0, 0x3ffe,
    ]);
    let mut session = debug_session(&rom, 1);
    let rule = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0xa0_3ffe },
        })
        .unwrap();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let outcome = frame(&mut session, &mut audio);
    assert!(matches!(outcome, RunOutcome::Stopped(_)), "{outcome:?}");
    assert_eq!(session.system.main_debug_pc(), 0xa0_3ffe & 0xff_ffff);
    session.clear_rule(rule).unwrap();
    // The session's breakpoint park is mid-instruction (Start), so the
    // Boundary-scoped straddle refusal itself is covered at core level
    // (debug_write_memory_boundary_prefetch_refill_and_straddle). What
    // holds at every park: an unrelated poke outside pc..pc+4 succeeds
    // even though the window at $A03FFE straddles the unreadable YM
    // port at $A04000.
    let cur = peek(&session, Z80_RAM_SP, 0, 1)[0];
    session.edit_memory(Z80_RAM_SP, 0, &[cur ^ 0xff]).unwrap();
    assert_eq!(session.system.sound_ram()[0x1ffe], 0x60);
}

#[test]
fn savestate_load_invalidates_undo_and_transcript_stays_out_of_saves() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let saved = session.save_slot("pre-poke").unwrap();
    let original = peek(&session, WORK_RAM_SP, 0xa0, 1)[0];
    session
        .edit_memory(WORK_RAM_SP, 0xa0, &[original ^ 0xff])
        .unwrap();
    assert!(transcript(&session).can_undo);
    session.load_slot(&saved).unwrap();
    assert_eq!(peek(&session, WORK_RAM_SP, 0xa0, 1), [original]);
    let view = transcript(&session);
    assert_eq!(view.entries.len(), 1, "history retained for display");
    assert!(!view.can_undo, "load makes entries historical");
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    // A fresh session loading the save starts with an empty transcript.
    let mut fresh = debug_session(&bra_rom(&[]), 2);
    fresh.load_slot(&saved).unwrap();
    assert!(transcript(&fresh).entries.is_empty());
}

#[test]
fn run_ahead_prediction_is_discarded_by_changing_poke_only() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut journal = crate::EffectJournal::default();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    assert_eq!(
        session.run_native_field(
            core::num::NonZeroU8::new(1),
            &mut journal,
            0,
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone
    );
    assert!(session.staging.run_ahead.is_some(), "prediction published");
    let cur = peek(&session, WORK_RAM_SP, 0xb0, 1);
    session.edit_memory(WORK_RAM_SP, 0xb0, &cur).unwrap();
    assert!(
        session.staging.run_ahead.is_some(),
        "no-op poke keeps the prediction"
    );
    session
        .edit_memory(WORK_RAM_SP, 0xb0, &[cur[0] ^ 0xff])
        .unwrap();
    assert!(
        session.staging.run_ahead.is_none(),
        "changing poke discards the prediction"
    );
    assert!(session.predicted_video().is_none());
}

#[test]
fn midfield_poke_preserves_emitted_prefix() {
    // Display-on program with a tile-0 pattern (crop fixture), ending in
    // a BRA loop so a breakpoint stops mid-field.
    let mut rom = super::crop_fixture(0x8144, 0x8c00);
    // Replace the trailing STOP with BRA.S * (last 4e72 2700 pair).
    let stop: Vec<u8> = [0x4e72u16, 0x2700]
        .iter()
        .flat_map(|w| u16::to_be_bytes(*w))
        .collect();
    let at = rom.windows(4).rposition(|w| w == stop.as_slice()).unwrap();
    rom[at..at + 4].copy_from_slice(&[0x60, 0xfe, 0x4e, 0x71]);
    let bra_pc = {
        // Reset PC is $100; the BRA is at the end of the emit stream.
        // fixture::header is 0x100 bytes and emit appends sequentially:
        // find the offset by subtracting from the ROM program end.
        u32::try_from(at).unwrap_or(0)
    };

    let run_to_midfield = |id: u64| {
        let mut session = debug_session(&rom, id);
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
        let rule = session
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc: bra_pc },
            })
            .unwrap();
        let outcome = frame(&mut session, &mut audio);
        assert!(matches!(outcome, RunOutcome::Stopped(_)), "{outcome:?}");
        assert!(session.staging.partial.is_some(), "mid-field stop");
        session.clear_rule(rule).unwrap();
        (session, audio)
    };

    let (mut poked, mut audio_a) = run_to_midfield(1);
    let (mut plain, mut audio_b) = run_to_midfield(2);
    assert_eq!(poked.cut(), plain.cut(), "same mid-field cut");
    let cut = poked.cut();
    let prefix_a = poked.field().unwrap().codes.to_vec();
    let prefix_b = plain.field().unwrap().codes.to_vec();
    assert_eq!(prefix_a, prefix_b);
    assert!(!prefix_a.is_empty());
    // Tile 0 row 0 plane 0 was all ones; clear its first byte.
    poked.edit_memory(VRAM_SP, 0, &[0x00]).unwrap();
    for session in [&mut poked, &mut plain] {
        // audio sinks are per-session below
        let _ = session;
    }
    assert_eq!(frame(&mut poked, &mut audio_a), RunOutcome::FrameDone);
    assert_eq!(frame(&mut plain, &mut audio_b), RunOutcome::FrameDone);
    let codes_a = poked.field().unwrap().codes.to_vec();
    let codes_b = plain.field().unwrap().codes.to_vec();
    assert_eq!(codes_a.len(), codes_b.len());
    let n = prefix_a.len();
    assert_eq!(
        &codes_a[..n],
        prefix_a.as_slice(),
        "dots emitted before the cut are verbatim"
    );
    assert_eq!(&codes_b[..n], prefix_b.as_slice());
    assert_eq!(&codes_a[..n], &codes_b[..n]);
    assert!(
        codes_a[n..].iter().zip(&codes_b[n..]).any(|(a, b)| a != b),
        "dots after the cut reflect the poke (cut {cut:?})"
    );
    assert_ne!(poked.digests(), plain.digests());
}
