// SPDX-License-Identifier: MPL-2.0
//! B6b register pokes and unified bounded freezes
//! (docs/debug-mutation.md §§4, 6, 7.3, 7.5).
use super::{fixture, *};
use crate::{DebugSession, M68K, M68K_SPACE, PaletteEdit, Z80, Z80_SPACE};
use top_host_api::{
    AddressSpace, DebugError, FreezeEntry, MutationChange, MutationOrigin, Probe, RegisterPoke,
    StepUnit, TranscriptView,
};

const ROM_SP: AddressSpace = AddressSpace(2);
const WORK_RAM_SP: AddressSpace = AddressSpace(3);
const VRAM_SP: AddressSpace = AddressSpace(5);
const CRAM_SP: AddressSpace = AddressSpace(6);
const SRAM_SP: AddressSpace = AddressSpace(8);

#[test]
fn a_palette_lock_arms_the_probe_until_it_is_released() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let edit = |locked| PaletteEdit::Set {
        index: 3,
        word: 0x0666,
        locked,
    };
    assert!(!session.armed());
    // An edit that is not locked holds nothing.
    session.edit_palette(edit(false)).unwrap();
    assert!(!session.armed());

    session.edit_palette(edit(true)).unwrap();
    assert!(session.armed());
    assert_eq!(frame(&mut session, &mut sink()), RunOutcome::FrameDone);
    assert!(session.armed());
    session.edit_palette(PaletteEdit::ResetLocks).unwrap();
    assert!(!session.armed());
}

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

fn sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn reg_value(session: &DebugSession, master: top_host_api::SourceId, name: &str) -> u64 {
    session
        .registers(master)
        .unwrap()
        .into_iter()
        .find(|r| r.name == name)
        .map_or(u64::MAX, |r| r.value)
}

#[test]
fn m68k_register_pokes_at_stopped_park_and_undo() {
    // STOP #$2700 parks the 68000 at Boundary x Stopped, one of the
    // admissible cuts (§4.1): architectural pokes land, PC refuses.
    let mut session = debug_session(&bra_rom(&[0x4e72, 0x2700]), 1);
    let mut audio = sink();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let before = counts(&session);
    let d0_before = reg_value(&session, M68K, "D0");
    session
        .poke_registers(&[RegisterPoke {
            master: M68K,
            name: "D0",
            value: 0x1234_5678,
        }])
        .unwrap();
    assert_eq!(reg_value(&session, M68K, "D0"), 0x1234_5678);
    let after = counts(&session);
    assert_eq!(after.0, before.0 + 1, "one epoch bump per batch");
    assert_eq!(after.1, before.1 + 1);
    assert_eq!(after.2, before.2 + 1);
    let entry = transcript(&session).entries.last().unwrap().clone();
    assert_eq!(entry.origin, MutationOrigin::RegisterPoke);
    assert!(matches!(
        &entry.changes[..],
        [MutationChange::Register {
            name: "D0",
            before: b,
            after: 0x1234_5678,
            ..
        }] if *b == d0_before
    ));
    // Identical poke is a no-op.
    session
        .poke_register(RegisterPoke {
            master: M68K,
            name: "D0",
            value: 0x1234_5678,
        })
        .unwrap();
    assert_eq!(counts(&session), after);
    // PC poke refuses Unavailable at Boundary x Stopped (§4.1).
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "PC",
            value: 0xff_1000,
        }),
        Err(DebugError::Unavailable)
    );
    assert_eq!(counts(&session), after);
    // Combined SR+USP+SSP+A7 batch in pinned order, then undo/redo.
    let (sr0, usp0, ssp0) = (
        reg_value(&session, M68K, "SR"),
        reg_value(&session, M68K, "USP"),
        reg_value(&session, M68K, "SSP"),
    );
    session
        .poke_registers(&[
            RegisterPoke {
                master: M68K,
                name: "A7",
                value: 0x3333,
            },
            RegisterPoke {
                master: M68K,
                name: "USP",
                value: 0x1111,
            },
            RegisterPoke {
                master: M68K,
                name: "SR",
                value: 0x0700,
            },
            RegisterPoke {
                master: M68K,
                name: "SSP",
                value: 0x2222,
            },
        ])
        .unwrap();
    assert_eq!(reg_value(&session, M68K, "SR") & 0x2000, 0);
    assert_eq!(
        reg_value(&session, M68K, "USP"),
        0x3333,
        "A7 last wins active slot"
    );
    assert_eq!(reg_value(&session, M68K, "SSP"), 0x2222);
    session.undo_mutation().unwrap();
    assert_eq!(reg_value(&session, M68K, "SR"), sr0);
    assert_eq!(reg_value(&session, M68K, "USP"), usp0);
    assert_eq!(reg_value(&session, M68K, "SSP"), ssp0);
    session.redo_mutation().unwrap();
    assert_eq!(reg_value(&session, M68K, "USP"), 0x3333);
    assert_eq!(reg_value(&session, M68K, "SSP"), 0x2222);
    // SR masking: bits outside 0xa71f are discarded, not refused.
    session
        .poke_register(RegisterPoke {
            master: M68K,
            name: "SR",
            value: 0xffff,
        })
        .unwrap();
    assert_eq!(reg_value(&session, M68K, "SR"), 0xa71f);
}

#[test]
fn register_poke_refusals_leave_state_untouched() {
    let mut session = debug_session(&bra_rom(&[0x7001]), 1);
    let mut audio = sink();
    // Fresh power-on park is inside reset entry: every poke refuses.
    let before = counts(&session);
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "D0",
            value: 1,
        }),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: Z80,
            name: "BC",
            value: 1,
        }),
        Err(DebugError::Unavailable)
    );
    // Internal-register refusals win at every position.
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "IRD",
            value: 1,
        }),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: Z80,
            name: "WZ",
            value: 1,
        }),
        Err(DebugError::Refused)
    );
    assert_eq!(counts(&session), before);
    // Step-park Z80 in reset still refuses; unknown names/targets refuse.
    session
        .step(StepUnit::Instruction { master: M68K })
        .unwrap();
    let _ = frame(&mut session, &mut audio);
    let before = counts(&session);
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "NOSUCH",
            value: 1,
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "PC",
            value: 0xff_1001,
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(counts(&session), before);
    // Integrity gate refuses at the session layer.
    session.integrity_gate.forced = true;
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: M68K,
            name: "D0",
            value: 1,
        }),
        Err(DebugError::Refused)
    );
    session.integrity_gate.forced = false;
}

#[test]
fn freeze_admission_is_pure_and_reasserts_at_boundary() {
    // MOVE.B #$11,$FF0010.L ; BRA.S *
    let rom = bra_rom(&[0x13fc, 0x0011, 0x00ff, 0x0010]);
    let mut session = debug_session(&rom, 1);
    let mut audio = sink();
    let frozen = peek(&session, WORK_RAM_SP, 0x10, 1);
    let before = counts(&session);
    let id = session.add_freeze(WORK_RAM_SP, 0x10, 1).unwrap();
    assert_eq!(counts(&session), before, "admission changes no accounting");
    assert_eq!(peek(&session, WORK_RAM_SP, 0x10, 1), frozen);
    let listed: Vec<FreezeEntry> = session.freezes();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].bytes, frozen);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(
        peek(&session, WORK_RAM_SP, 0x10, 1),
        frozen,
        "freeze reasserts the guest-written byte at the boundary"
    );
    let after_first = counts(&session);
    assert_eq!(after_first.0, before.0 + 1, "one epoch bump for the batch");
    assert_eq!(after_first.1, before.1 + 1);
    let view = transcript(&session);
    let freeze_entries: Vec<_> = view
        .entries
        .iter()
        .filter(|e| e.origin == MutationOrigin::Freeze)
        .collect();
    assert_eq!(freeze_entries.len(), 1);
    // The guest loop no longer writes the byte: a no-change application
    // counts nothing.
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(counts(&session), after_first);
    // Removal stops reassertion.
    session.remove_freeze(id).unwrap();
    assert!(session.freezes().is_empty());
    session.edit_memory(WORK_RAM_SP, 0x10, &[0x77]).unwrap();
    let before_run = counts(&session);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, WORK_RAM_SP, 0x10, 1), [0x77]);
    assert_eq!(counts(&session), before_run, "no freeze, no application");
    assert_eq!(session.remove_freeze(id), Err(DebugError::InvalidTarget));
}

#[test]
fn freeze_reassertion_over_4096_bytes_splits_transcript() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = sink();
    let original = peek(&session, WORK_RAM_SP, 0, 8192);
    session.add_freeze(WORK_RAM_SP, 0, 8192).unwrap();
    for chunk in 0..2 {
        session
            .edit_memory(WORK_RAM_SP, chunk * 4096, &vec![0xa5; 4096])
            .unwrap();
    }
    let before_run = counts(&session);
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, WORK_RAM_SP, 0, 8192), original);
    let after_run = counts(&session);
    assert_eq!(
        after_run.0,
        before_run.0 + 1,
        "one epoch bump for the batch"
    );
    assert_eq!(after_run.1, before_run.1 + 1, "one outside bump");
    let view = transcript(&session);
    let freeze_entries: Vec<_> = view
        .entries
        .iter()
        .filter(|e| e.origin == MutationOrigin::Freeze)
        .collect();
    assert!(freeze_entries.len() >= 2, "8192 changed bytes split");
    let mut total = 0usize;
    for entry in &freeze_entries {
        let changed: usize = entry
            .changes
            .iter()
            .map(|c| match c {
                MutationChange::Memory { before, .. } => before.len(),
                MutationChange::Register { .. } => 0,
            })
            .sum();
        assert!(changed <= 4096, "each entry within the cap");
        total += changed;
        assert_eq!(entry.epoch, after_run.0, "split entries share the epoch");
    }
    assert_eq!(total, 8192);
    for pair in freeze_entries.windows(2) {
        assert_eq!(pair[0].cut, pair[1].cut, "split entries share the cut");
        assert!(pair[1].seq > pair[0].seq);
    }
}

#[test]
fn freeze_caps_and_space_refusals() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    for i in 0..256u64 {
        session.add_freeze(WORK_RAM_SP, i, 1).unwrap();
    }
    assert_eq!(
        session.add_freeze(WORK_RAM_SP, 300, 1),
        Err(DebugError::QueueFull)
    );
    assert_eq!(
        session.freezes().len(),
        256,
        "nothing registered on overflow"
    );
    session.clear_freezes().unwrap();
    assert!(session.freezes().is_empty());
    // Byte bound: a full 64 KiB work-RAM freeze leaves no room.
    session.add_freeze(WORK_RAM_SP, 0, 65_536).unwrap();
    assert_eq!(
        session.add_freeze(VRAM_SP, 0, 1),
        Err(DebugError::QueueFull)
    );
    session.clear_freezes().unwrap();
    // Space and range refusals.
    assert_eq!(session.add_freeze(ROM_SP, 0, 1), Err(DebugError::Refused));
    assert_eq!(
        session.add_freeze(M68K_SPACE, 0xff_0000, 1),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.add_freeze(Z80_SPACE, 0, 1),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.add_freeze(SRAM_SP, 0, 1),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.add_freeze(WORK_RAM_SP, 0, 0),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.add_freeze(WORK_RAM_SP, 65_535, 2),
        Err(DebugError::InvalidTarget)
    );
    assert!(session.freezes().is_empty(), "refusals register nothing");
}

#[test]
fn freeze_lifecycle_load_integrity_detach_and_rewind() {
    // MOVE.B #$11,$FF0010.L ; BRA.S *
    let rom = bra_rom(&[0x13fc, 0x0011, 0x00ff, 0x0010]);
    let mut session = debug_session(&rom, 1);
    let mut audio = sink();
    let frozen = peek(&session, WORK_RAM_SP, 0x10, 1);
    session.add_freeze(WORK_RAM_SP, 0x10, 1).unwrap();
    session
        .edit_palette(PaletteEdit::Set {
            index: 3,
            word: 0x0666,
            locked: true,
        })
        .unwrap();
    // Detach keeps session locks (§6).
    session.staging.debug.detach();
    assert_eq!(session.freezes().len(), 1);
    assert_eq!(session.vdp_palette_locks()[3], Some(0x0666));
    // Integrity-on clears locks/freeze and pending edits.
    session.set_integrity_mode(true).unwrap();
    assert!(session.freezes().is_empty());
    assert_eq!(session.vdp_palette_locks()[3], None);
    assert_eq!(
        session.add_freeze(WORK_RAM_SP, 0x10, 1),
        Err(DebugError::Refused)
    );
    session.set_integrity_mode(false).unwrap();
    // Savestate load clears; the transcript becomes historical.
    session.add_freeze(WORK_RAM_SP, 0x10, 1).unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let saved = session.save_slot("b6b").unwrap();
    session.load_slot(&saved).unwrap();
    assert!(session.freezes().is_empty(), "load clears freezes");
    assert!(!transcript(&session).can_undo);
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    // Rewind keeps freezes but makes the transcript historical.
    let mut session = debug_session(&rom, 2);
    let mut audio = sink();
    session.enable_rewind(64 * 1024 * 1024);
    session.capture_rewind().unwrap();
    session.add_freeze(WORK_RAM_SP, 0x10, 1).unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, WORK_RAM_SP, 0x10, 1), frozen);
    session.capture_rewind().unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    session.rewind(1).unwrap();
    let mut audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(session.freezes().len(), 1, "rewind keeps freezes");
    assert!(
        !transcript(&session).can_undo,
        "rewind: historical transcript"
    );
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    // The next boundary reasserts after drift.
    session
        .edit_memory(WORK_RAM_SP, 0x10, &[frozen[0] ^ 0xff])
        .unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, WORK_RAM_SP, 0x10, 1), frozen);
}

#[test]
fn palette_counting_is_per_boundary_application_not_admission() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = sink();
    let before = counts(&session);
    session
        .edit_palette(PaletteEdit::Set {
            index: 5,
            word: 0x0eee,
            locked: true,
        })
        .unwrap();
    assert_eq!(counts(&session), before, "admission counts nothing (§6)");
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(peek(&session, CRAM_SP, 10, 2), [0x0e, 0xee]);
    let applied = counts(&session);
    assert_eq!(applied.0, before.0 + 1, "one epoch bump for the batch");
    assert_eq!(applied.1, before.1 + 1);
    assert_eq!(applied.2, before.2 + 1);
    assert_eq!(
        transcript(&session).entries[0].origin,
        MutationOrigin::PaletteEdit
    );
    // No guest CRAM writes: lock reapplication is a no-op.
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(counts(&session), applied);
    // An identical pending word is a no-op too (no per-word epoch bump).
    session
        .edit_palette(PaletteEdit::Set {
            index: 5,
            word: 0x0eee,
            locked: false,
        })
        .unwrap();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(counts(&session), applied);
    assert_eq!(session.system.debug_palette_word(5), Some(0x0eee));
}

#[test]
fn empty_freeze_table_matches_baseline() {
    // §7.1: a session that never admits a mutation (or admits and removes
    // one) runs instruction-identically to baseline.
    let rom = bra_rom(&[0x7001]);
    let run = |mut session: DebugSession, touch: bool| {
        let mut audio = sink();
        if touch {
            let id = session.add_freeze(VRAM_SP, 0, 16).unwrap();
            session.remove_freeze(id).unwrap();
            session.clear_freezes().unwrap();
        }
        for _ in 0..2 {
            assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
        }
        let digests = session.digests();
        let hash = {
            let (mut scratch, mut cache) = session.system.hash_tools();
            session.system.state_hash(&mut scratch, &mut cache).unwrap()
        };
        (
            digests,
            hash,
            session.system.debug_epoch(),
            session.outside_writes(),
        )
    };
    let plain = run(debug_session(&rom, 1), false);
    let touched = run(debug_session(&rom, 2), true);
    assert_eq!(plain, touched);
}

#[test]
fn z80_register_refusals_at_session_surface() {
    let mut session = debug_session(&bra_rom(&[]), 1);
    let mut audio = sink();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let before = counts(&session);
    // The Z80 is still held in reset by the boot program's park: pokes
    // refuse Unavailable and leave registers untouched.
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: Z80,
            name: "IM",
            value: 3,
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: Z80,
            name: "ei",
            value: 1,
        }),
        Err(DebugError::Refused)
    );
    assert_eq!(counts(&session), before);
}

#[test]
fn z80_poke_attempt_at_halt_field_park() {
    // 68000: assert busreq, release Z80 reset, poll busack, write HALT
    // at $A00000, drop busreq, BRA.S *. The Z80 then spins in HALT
    // dummy cycles. At the field-end park the Z80 may stand at
    // HaltSample (admitted except PC, §4.2) or mid-sample (refused);
    // either way the accounting must match the outcome exactly. The
    // full §4.2 table is covered at engine/core level.
    let rom = bra_rom(&[
        0x33fc, 0x0100, 0x00a1, 0x1100, 0x33fc, 0x0100, 0x00a1, 0x1200, 0x3039, 0x00a1, 0x1100,
        0x0800, 0x0008, 0x66f4, 0x13fc, 0x0076, 0x00a0, 0x0000, 0x33fc, 0x0000, 0x00a1, 0x1100,
    ]);
    let mut session = debug_session(&rom, 1);
    let mut audio = sink();
    assert_eq!(frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let before = counts(&session);
    let bc = session.poke_register(RegisterPoke {
        master: Z80,
        name: "BC",
        value: 0x4321,
    });
    match bc {
        Ok(()) => {
            assert_eq!(reg_value(&session, Z80, "BC"), 0x4321);
            assert_eq!(
                session.poke_register(RegisterPoke {
                    master: Z80,
                    name: "PC",
                    value: 0x100,
                }),
                Err(DebugError::Unavailable),
                "PC refuses at a halt park"
            );
            assert_eq!(
                session.poke_register(RegisterPoke {
                    master: Z80,
                    name: "IM",
                    value: 3,
                }),
                Err(DebugError::InvalidTarget)
            );
            assert_eq!(counts(&session).0, before.0 + 1);
        }
        Err(DebugError::Unavailable) => {
            assert_eq!(counts(&session), before, "refusal accounts nothing");
        }
        other => panic!("unexpected BC poke result {other:?}"),
    }
}
