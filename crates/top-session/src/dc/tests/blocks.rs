// SPDX-License-Identifier: MPL-2.0
//! Balanced (the block engine) against Accurate (the reference loop), through
//! everything the session can do to the machine between two fields.

use top_host_api::{
    DC_SH4, DcCommand, ExecutionProfile, ExecutionReport, FamilyCommand, Rule, RuleSelector,
    WorkspaceCommand,
};

use super::*;

/// Where the loop is, in main memory without a cache.
pub(super) const LOOP: u32 = 0xAC00_1000;
/// Turns of the loop between two changes of its first instruction. A turn takes
/// 6 clocks and a field of [`VGA`] 3.33 million, so there are three changes in a
/// field. The first comes after half the turns. A field therefore ends far from
/// a change, and the constant at the end differs from one field to the next.
const TURNS: u32 = 185_000;
pub(super) const ONE: u16 = 0xE201; // mov #1, r2
pub(super) const FIVE: u16 = 0xE205; // mov #5, r2

/// A loop in main memory that adds a constant to r3 and stores it in texture
/// memory. After [`TURNS`] turns it rewrites the instruction with the constant.
/// A stale block adds the wrong constant, which every later state shows.
pub(super) fn counting() -> Box<[u8]> {
    let words = [
        ONE, 0x332C, // loop: mov #1, r2; add r2, r3
        0x2432, 0x4610, // mov.l r3, @r4; dt r6
        0x8BFA, 0x2871, // bf loop; mov.w r7, @r8
        0x66A3, 0x27BA, // mov r10, r6; xor r11, r7
        0xAFF6, 0x0009, // bra loop; nop
    ];
    let registers = [
        (3, 0),
        (4, 0xA500_0000),
        (6, TURNS / 2),
        (7, FIVE.into()),
        (8, LOOP),
        (10, TURNS),
        (11, u32::from(ONE ^ FIVE)),
    ];
    looping(&[], &words, &registers)
}

/// Sets the VGA mode, makes `stores`, puts `words` at [`LOOP`], loads the
/// registers and enters the loop.
pub(super) fn looping(stores: &[(u32, u32)], words: &[u16], registers: &[(u16, u32)]) -> Box<[u8]> {
    let mode = OFFSETS.map(|offset| REGS + offset).into_iter().zip(VGA);
    let mut stores: Vec<_> = mode.chain(stores.iter().copied()).collect();
    let pairs = words
        .chunks_exact(2)
        .map(|pair| u32::from(pair[1]) << 16 | u32::from(pair[0]));
    stores.extend((LOOP..).step_by(4).zip(pairs));
    let mut rom = program(&stores);
    // After the constants of `program`, within reach of a PC-relative load.
    let pool = 0x300 + 8 * stores.len();
    let sleep = rom
        .chunks_exact(2)
        .position(|word| word == 0x001B_u16.to_le_bytes())
        .unwrap();
    // In place of the sleep.
    let mut code = Vec::new();
    let entry = [(12, LOOP)];
    for (n, &(register, value)) in registers.iter().chain(&entry).enumerate() {
        let place = pool + 4 * n;
        rom[place..place + 4].copy_from_slice(&value.to_le_bytes());
        let base = ((2 * (sleep + code.len())) & !3) + 4;
        let distance = u16::from(u8::try_from((place - base) / 4).unwrap());
        code.push(0xD000 | register << 8 | distance);
    }
    code.extend([0x4C2B, 0x0009]); // jmp @r12; nop
    for (bytes, word) in rom[2 * sleep..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    rom
}

pub(super) fn boot(rom: Box<[u8]>, play: bool) -> DcSession {
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    let mut session = DcSession::boot(setup(profile, rom), NonZeroU64::MIN, &Serial).unwrap();
    session.set_play(play);
    session
}

fn executed(session: &DcSession) -> u64 {
    session.blocks().unwrap().engine().stats().blocks_executed
}

/// The constant that the loop adds now.
fn constant(session: &DcSession) -> u16 {
    let memory = session.system().machine().main_memory();
    u16::from_le_bytes([memory[0x1000], memory[0x1001]])
}

/// Runs both for some fields and compares everything after each.
#[track_caller]
pub(super) fn same(left: &mut DcSession, right: &mut DcSession, fields: usize) {
    for field in 0..fields {
        let (a, b) = (run(left), run(right));
        assert_eq!(a.0, b.0, "picture of field {field}");
        assert_eq!((a.1.0, a.1.1), (b.1.0, b.1.1), "sound of field {field}");
        assert_eq!(left.cut(), right.cut(), "field {field}");
        assert_eq!(left.digests(), right.digests(), "field {field}");
        assert_eq!(
            left.state_hash().unwrap(),
            right.state_hash().unwrap(),
            "field {field}"
        );
    }
}

/// The constant that comes after this one.
const fn other(constant: u16) -> u16 {
    constant ^ ONE ^ FIVE
}

/// Runs both together until the loop adds `wanted`, normally one field.
#[track_caller]
fn until(left: &mut DcSession, right: &mut DcSession, wanted: u16) {
    for _ in 0..3 {
        if constant(right) == wanted {
            return;
        }
        same(left, right, 1);
    }
    panic!("the loop never added {wanted:#x}");
}

#[test]
fn balanced_is_the_same_machine_and_says_so() {
    let mut exact = boot(counting(), false);
    let mut play = boot(counting(), true);
    assert_eq!(exact.execution(), Some(ExecutionReport::EXACT));
    let report = play.execution().unwrap();
    assert!(report.valid());
    assert_eq!(report.selected, ExecutionProfile::Play);
    assert_eq!(report.identity, ExecutionReport::EXACT.identity);
    same(&mut exact, &mut play, 2);
    assert!(executed(&play) > 1_000, "{}", executed(&play));

    // What the player does between two fields.
    let mut input = play.device_state(DevicePath::port(0)).unwrap();
    input.actions = 1;
    for session in [&mut exact, &mut play] {
        event(session, device(0, input)).unwrap();
        session.set_device(1, CONTROLLER).unwrap();
        event(session, HostEventKind::DiscEjected(true)).unwrap();
    }
    same(&mut exact, &mut play, 1);
    for session in [&mut exact, &mut play] {
        event(session, HostEventKind::DiscEjected(false)).unwrap();
        event(session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
    }
    same(&mut exact, &mut play, 1);
}

#[test]
fn a_state_goes_from_one_profile_to_the_other_without_stale_blocks() {
    let mut exact = boot(counting(), false);
    let mut play = boot(counting(), true);
    // One field changes the constant three times, so the engine has had both.
    same(&mut exact, &mut play, 1);
    let saved = constant(&play);
    let states = [StateContext::File, StateContext::SameInstance].map(|context| {
        let by_exact = exact.save_bytes(context).unwrap();
        let by_play = play.save_bytes(context).unwrap();
        assert!(by_exact == by_play, "the profile is in the file");
        (context, by_exact, by_play)
    });
    for (turn, (context, by_exact, by_play)) in states.into_iter().enumerate() {
        // The engine holds the loop with the other constant.
        until(&mut exact, &mut play, other(saved));
        exact.load_bytes(context, &by_play).unwrap();
        play.load_bytes(context, &by_exact).unwrap();
        assert_eq!(constant(&play), saved);
        same(&mut exact, &mut play, 1);

        // The two change places in the middle of a run, and then back.
        exact.set_play(turn == 0);
        play.set_play(turn == 1);
        same(&mut exact, &mut play, 1);
    }
}

#[test]
fn a_speculative_field_leaves_nothing_behind() {
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    let mut exact = boot(counting(), false);
    let mut play = boot(counting(), true);
    same(&mut exact, &mut play, 1);
    let saved = constant(&play);
    let start = play.save_bytes(StateContext::SameInstance).unwrap();
    for _ in 0..3 {
        if constant(&play) == other(saved) {
            break;
        }
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Heard(0, 0),
            effects: &mut NoEffects,
        };
        let outcome = play.run_frame(speculative, &mut out);
        assert_eq!(outcome, RunOutcome::FrameDone);
    }
    assert_eq!(constant(&play), other(saved));
    play.load_bytes(StateContext::SameInstance, &start).unwrap();
    assert_eq!(constant(&play), saved);
    same(&mut exact, &mut play, 2);
}

/// A breakpoint and a journal use the reference loop, and the blocks go on
/// after them with the memory as it is then.
#[test]
fn watching_uses_the_reference_loop() {
    let journal = |session: &mut DcSession, frames| {
        let command = WorkspaceCommand::Family(FamilyCommand::Dc(DcCommand::MapleLog(frames)));
        command.apply(session.probe().unwrap()).unwrap();
    };
    let mut exact = boot(counting(), false);
    let mut play = boot(counting(), true);
    same(&mut exact, &mut play, 2);

    let before = executed(&play);
    journal(&mut play, Some(8));
    until(&mut exact, &mut play, FIVE);
    until(&mut exact, &mut play, ONE);
    assert_eq!(executed(&play), before);
    journal(&mut play, None);
    same(&mut exact, &mut play, 2);
    assert!(executed(&play) > before);

    // The store of the new constant is the sixth instruction of the loop.
    let rule = Rule {
        source: DC_SH4,
        selector: RuleSelector::Instruction { pc: LOOP + 10 },
    };
    let stops = [&mut exact, &mut play].map(|session| {
        let id = session.set_rule(rule.clone()).unwrap();
        let cut = (0..60).find_map(|_| {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut Heard(0, 0),
                effects: &mut NoEffects,
            };
            match session.run_frame(RETAIN, &mut out) {
                RunOutcome::Stopped(reason) => Some(reason.cut),
                RunOutcome::FrameDone => None,
            }
        });
        session.clear_rule(id).unwrap();
        (cut.expect("a stop"), session.state_hash().unwrap())
    });
    assert_eq!(stops[0], stops[1]);
    same(&mut exact, &mut play, 3);
}
