// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_core::coleco::{Config, Expansion};
use top_host_api::{
    CoreSession, FrameOutputs, PcmBatch, ResetKind, RunControl, RunOutcome, VideoOut,
};

use super::*;
use crate::coleco::ColecoBoot;

/// The main loop calls a routine with one argument byte behind the call,
/// counts in IX, copies four bytes and selects the joystick half. The routine
/// counts in IY and stores its argument at `$7000`.
fn boot(cartridge: Cartridge, expansion: Expansion) -> ColecoSession {
    let mut rom = vec![0; 0x2000];
    for (at, code) in [
        (
            0x00,
            &[
                0x31, 0x00, 0x74, // $00: LD SP,$7400
                0xcd, 0x20, 0x00, 0x07, // $03: CALL $0020, argument 7
                0xdd, 0x23, // $07: INC IX
                0x21, 0x00, 0x00, // $09: LD HL,$0000
                0x11, 0x00, 0x71, // $0C: LD DE,$7100
                0x01, 0x04, 0x00, // $0F: LD BC,4
                0xed, 0xb0, // $12: LDIR
                0xd3, 0xc0, // $14: OUT ($C0),A
                0x18, 0xeb, // $16: JR $0003
            ][..],
        ),
        (
            0x20,
            &[
                0xe1, 0x7e, 0x23, 0xe5, // $20: POP HL; LD A,(HL); INC HL; PUSH HL
                0xfd, 0x23, // $24: INC IY
                0x32, 0x00, 0x70, // $26: LD ($7000),A
                0xc9, // $29: RET
            ],
        ),
    ] {
        rom[at..at + code.len()].copy_from_slice(code);
    }
    ColecoSession::boot(
        ColecoBoot {
            config: Config {
                expansion,
                ..Config::default()
            },
            firmware: Some(rom.into()),
            cartridge,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn session() -> ColecoSession {
    boot(Cartridge::Empty, Expansion::None)
}

struct Sound(usize);

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run and return the stop, if one came, and the number of sound frames.
fn run(session: &mut ColecoSession) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: top_host_api::ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let stop = match session.run_frame(control, &mut out) {
        RunOutcome::FrameDone => None,
        RunOutcome::Stopped(stop) => Some(stop),
    };
    (stop, sound.0)
}

fn stop(session: &mut ColecoSession) -> StopReason {
    run(session).0.expect("a stop")
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn filter(space: AddressSpace, address: u64, kind: AccessKind) -> AccessFilter {
    AccessFilter {
        space: AccessSpace::Architectural(space),
        addresses: address..=address,
        kind,
        lanes: 1,
        phase: AccessPhase::Post,
        value: None,
        status: None,
    }
}

fn watch(access: AccessFilter) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::ConditionalAccess {
            access,
            options: RuleOptions::default(),
        },
    }
}

/// IX of the main loop and IY of the routine.
fn counts(session: &ColecoSession) -> [u16; 2] {
    let registers = session.machine().cpu_registers();
    [registers.ix, registers.iy]
}

#[test]
fn a_breakpoint_stops_before_the_instruction_each_time() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x07)).unwrap();
    for round in 0..3 {
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc: 0x07 });
        let location = reason.stops[0].location.as_ref().unwrap();
        assert_eq!((location.pc, &location.bytes[..]), (7, &[0xdd, 0x23][..]));
        assert_eq!(counts(&session), [round, round + 1]);
    }
    let status = session.rule_status(id).unwrap();
    assert_eq!([status.matches, status.actions], [3, 3]);
    assert_eq!(session.rule_hits().len(), 3);
}

#[test]
fn continuing_after_a_breakpoint_gives_the_same_state_picture_and_sound() {
    let mut plain = session();
    let mut stopped = session();
    // One of these stops is at a start of a fetch, the other one tick later.
    let ids = [0x09, 0x26].map(|pc| stopped.set_rule(breakpoint(pc)).unwrap());
    for _ in 0..60 {
        assert!(!stop(&mut stopped).field_finalized);
        assert!(Probe::field(&stopped).is_none());
    }
    // Well inside the picture.
    assert!(stopped.beam().unwrap().line > 0);
    for id in ids {
        stopped.clear_rule(id).unwrap();
    }
    assert!(!stopped.armed());
    for _ in 0..2 {
        let (none, frames) = run(&mut plain);
        assert!(none.is_none());
        assert_eq!(run(&mut stopped), (None, frames));
        assert_eq!(plain.cut(), stopped.cut());
        assert_eq!(plain.state_hash().unwrap(), stopped.state_hash().unwrap());
        assert!(plain.digests().is_some());
        assert_eq!(plain.digests(), stopped.digests());
        let field = Probe::field(&stopped).unwrap();
        assert_eq!(field.codes, Probe::field(&plain).unwrap().codes);
    }
}

#[test]
fn a_watchpoint_stops_before_or_after_the_byte_moves() {
    let mut session = session();
    let id = session
        .set_rule(watch(filter(MEMORY, 0x7000, AccessKind::Write)))
        .unwrap();
    let reason = stop(&mut session);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::Access {
            address: 0x7000,
            kind: AccessKind::Write,
            value: Some(7),
            ..
        }
    ));
    // The write ends its instruction, and the stop still names it.
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, 0x26);
    let mut argument = filter(MEMORY, 0x06, AccessKind::Read);
    argument.value = Some(7);
    session.replace_rule(id, watch(argument.clone())).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, 0x21);
    let id = session.rules()[0].0;
    argument.value = Some(8);
    let id = session.replace_rule(id, watch(argument)).unwrap();
    assert!(run(&mut session).0.is_none());
    // A port, before the strobe reaches the controllers.
    let mut port = filter(PORTS, 0xc0, AccessKind::Write);
    port.phase = AccessPhase::Pre;
    session.replace_rule(id, watch(port)).unwrap();
    let reason = stop(&mut session);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::Access {
            address: 0xc0,
            phase: AccessPhase::Pre,
            value: None,
            ..
        }
    ));
    assert_eq!(session.pc(), 0x14);
}

#[test]
fn steps_go_over_into_and_out_of_a_call_with_an_argument() {
    let mut session = session();
    let step = |session: &mut ColecoSession, unit| {
        let id = session.step(unit).unwrap();
        let reason = stop(session);
        assert!(!reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert!(!session.armed());
        session.pc()
    };
    let into = StepUnit::Instruction { master: CPU };
    let over = StepUnit::Over { master: CPU };
    let out = StepUnit::Out { master: CPU };
    let to = |pc| StepUnit::RunTo { master: CPU, pc };
    assert_eq!(step(&mut session, into), 0x03);
    assert_eq!(step(&mut session, over), 0x07);
    assert_eq!(counts(&session), [0, 1]);
    assert_eq!(step(&mut session, over), 0x09);
    assert_eq!(step(&mut session, to(0x12)), 0x12);
    // The block copy repeats at its own address.
    assert_eq!(step(&mut session, into), 0x12);
    assert_eq!(session.machine().cpu_registers().bc, 3);
    assert_eq!(step(&mut session, over), 0x14);
    assert_eq!(session.machine().cpu_registers().bc, 0);
    assert_eq!(step(&mut session, over), 0x16);
    assert_eq!(step(&mut session, into), 0x03);
    assert_eq!(step(&mut session, into), 0x20);
    assert_eq!(step(&mut session, over), 0x21);
    assert_eq!(step(&mut session, to(0x26)), 0x26);
    assert_eq!(step(&mut session, out), 0x07);
    assert_eq!(counts(&session), [1, 2]);
}

#[test]
fn line_and_field_steps_end_on_the_raster() {
    let mut session = session();
    for line in 1..4 {
        session.step(StepUnit::Line).unwrap();
        assert!(!stop(&mut session).field_finalized);
        let beam = session.beam().unwrap();
        assert_eq!((beam.frame, beam.line, beam.clock), (0, line, 0));
    }
    let end = session.field_target().unwrap().target;
    session.step(StepUnit::Field).unwrap();
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert_eq!([reason.cut, session.cut()], [end; 2]);
    assert!(Probe::field(&session).is_some());
    let beam = session.beam().unwrap();
    assert_eq!((beam.frame, beam.line, beam.clock), (1, 0, 0));
}

#[test]
fn a_reset_keeps_the_rules_and_drops_the_open_field() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x07)).unwrap();
    stop(&mut session);
    assert!(session.partial.is_some());
    session.step(StepUnit::Field).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.partial.is_none());
    assert!(session.rule_hits().is_empty());
    let reason = stop(&mut session);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(counts(&session), [0, 1]);
    // The button resets the processor only: the raster runs on.
    session.clear_rule(id).unwrap();
    let end = session.field_target().unwrap().target;
    session.reset(ResetKind::Soft).unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.cut(), end);
    assert!(session.coleco_board().unwrap().reset);
}

#[test]
fn what_the_machine_cannot_report_is_refused() {
    let mut session = session();
    let mut refuse = |rule| session.set_rule(rule).unwrap_err();
    assert_eq!(refuse(breakpoint(0x1_0000)), DebugError::InvalidTarget);
    let access = |space, address| watch(filter(space, address, AccessKind::Write));
    assert_eq!(refuse(access(MEMORY, 0x1_0000)), DebugError::InvalidTarget);
    assert_eq!(refuse(access(PORTS, 0x100)), DebugError::InvalidTarget);
    assert_eq!(refuse(access(AddressSpace(3), 0)), DebugError::Unsupported);
    let mut before = filter(MEMORY, 0x7000, AccessKind::Write);
    before.phase = AccessPhase::Pre;
    before.value = Some(7);
    assert_eq!(refuse(watch(before)), DebugError::Unsupported);
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert!(!session.armed());
}

#[test]
fn views_show_the_memories_and_edits_reach_the_ram() {
    let mut session = session();
    let mut bytes = [0; 4];
    session.peek(MEMORY, 0x03, &mut bytes).unwrap();
    assert_eq!(bytes, [0xcd, 0x20, 0x00, 0x07]);
    // The RAM repeats every 1 KiB.
    session.edit_memory(MEMORY, 0x6bfe, &[1, 2, 3]).unwrap();
    session.peek(MEMORY, 0x73fe, &mut bytes[..2]).unwrap();
    assert_eq!(bytes[..2], [1, 2]);
    session.peek(AddressSpace(3), 0, &mut bytes[..1]).unwrap();
    assert_eq!(bytes[0], 3);
    assert_eq!(session.memory_len(AddressSpace(3)), Some(0x400));
    assert_eq!(session.memory_len(AddressSpace(4)), Some(0x4000));
    // Not fitted, and a port has no byte to show.
    for space in [AddressSpace(5), AddressSpace(6), PORTS] {
        assert_eq!(session.memory_len(space), None);
        assert!(session.peek(space, 0, &mut bytes).is_err());
    }
    assert_eq!(session.editable_spaces(), [MEMORY, AddressSpace(3)]);
    for (space, address) in [(MEMORY, 0), (MEMORY, 0x5fff), (AddressSpace(4), 0)] {
        let refused = session.edit_memory(space, address, &[0, 0]);
        assert_eq!(refused, Err(DebugError::Refused));
    }
    let past = session.edit_memory(MEMORY, 0xffff, &[0, 0]);
    assert_eq!(past, Err(DebugError::InvalidTarget));
}

#[test]
fn registers_change_between_two_instructions() {
    let mut session = session();
    session.set_rule(breakpoint(0x09)).unwrap();
    stop(&mut session);
    let poke = |name, value| RegisterPoke {
        master: CPU,
        name,
        value,
    };
    let shown = session.registers(CPU).unwrap();
    for register in &shown {
        assert!(poked(register.name).is_ok(), "{}", register.name);
    }
    session
        .poke_registers(&[poke("IX", 0x1234), poke("PC", 0x07)])
        .unwrap();
    assert_eq!(session.pc(), 0x07);
    let refused = [("A", 0x100), ("IFF1", 2), ("Q", 0), ("IM", 3)];
    for (name, value) in refused {
        let result = session.poke_registers(&[poke(name, value)]);
        assert_eq!(result, Err(DebugError::InvalidTarget), "{name}");
    }
    stop(&mut session);
    assert_eq!(counts(&session), [0x1235, 1]);
}

#[test]
fn a_listing_follows_the_code() {
    let session = session();
    let rows = session.listing(CPU, 0x12, 3).unwrap();
    let starts: Vec<_> = rows.iter().map(|row| (row.pc, row.bytes.len())).collect();
    assert_eq!(starts, [(0x12, 2), (0x14, 2), (0x16, 2)]);
    // No symbols, so the target shows only in the text.
    assert_eq!(rows[2].target, None);
    assert!(rows[2].text.contains("0003"), "{}", rows[2].text);
    for row in rows {
        let text = session.disassemble(CPU, row.pc, &row.bytes);
        assert_eq!(text.as_deref(), Some(row.text.as_str()));
    }
}

#[test]
fn the_board_view_shows_the_latches_the_bank_and_the_module() {
    let mut plain = session();
    let view = plain.coleco_board().unwrap();
    assert_eq!((view.cartridge, view.module), (None, None));
    // The latch starts on the keypad half.
    assert!(view.keypad_half && !view.video_interrupt && !view.reset);
    plain.set_rule(breakpoint(0x16)).unwrap();
    stop(&mut plain);
    let view = plain.coleco_ext().unwrap().coleco_board().unwrap();
    assert!(!view.keypad_half);

    // Sixteen banks of 16 KiB, with a header in the last one.
    let mut image = vec![0; 0x4_0000];
    image[0x3_c000..0x3_c002].copy_from_slice(&[0x55, 0xaa]);
    let cartridge = Cartridge::from_image(image.into(), None).unwrap();
    let session = boot(cartridge, Expansion::SuperGameModule);
    let view = session.coleco_board().unwrap();
    assert_eq!(
        view.cartridge,
        Some(ColecoCartridgeView {
            board: ColecoCartridgeBoard::MegaCart,
            bank: Some(ColecoBankView { bank: 0, banks: 16 }),
            eeprom: None,
        })
    );
    assert_eq!(view.module, Some(ColecoModuleView::default()));
    assert_eq!(session.memory_len(AddressSpace(5)), Some(0x4_0000));
    assert_eq!(session.memory_len(AddressSpace(6)), Some(0x8000));
    assert!(session.editable_spaces().contains(&AddressSpace(6)));
}
