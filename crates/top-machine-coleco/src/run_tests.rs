// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel, running programs assembled here by hand and
//! placed in the firmware socket.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_coleco::{controller::SuperAction, memory::FIRMWARE_LEN, timing};
use top_core::{Inspect, Rewind, RunOutcome, System, TableKind};
use top_state::{Slot, StateHash, file::Directory};
use top_time::Time;

use super::*;

const CLOCK: u64 = timing::CPU_TICKS as u64;

/// Completed bus cycles in order.
#[derive(Default)]
struct Cycles(Vec<Seen>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Seen {
    kind: CycleKind,
    addr: u32,
    data: u32,
    grant: u64,
    effect: u64,
    end: u64,
}

impl Observer for Cycles {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            kind,
            addr,
            data,
            grant,
            effect,
            end,
            ..
        } = *event
        {
            self.0.push(Seen {
                kind,
                addr,
                data,
                grant,
                effect,
                end,
            });
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl Rewind for Cycles {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

/// An 8 KiB image with code at the given addresses and `NOP` elsewhere.
fn image(parts: &[(usize, &[u8])]) -> Firmware {
    let mut rom = vec![0; FIRMWARE_LEN];
    for (at, code) in parts {
        rom[*at..*at + code.len()].copy_from_slice(code);
    }
    rom.into()
}

fn power_on(config: Config, firmware: &Firmware) -> System<Coleco> {
    Coleco::power_on(
        config,
        Some(firmware.clone()),
        Cartridge::Empty,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run_to(system: &mut System<Coleco>, tick: u64) -> Vec<Seen> {
    let mut trace = Inspect::trace(Cycles::default(), TableKind::Exact);
    let at = Time::md(tick);
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut trace, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    trace.obs.0
}

fn hash(system: &mut System<Coleco>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn push(
    system: &mut System<Coleco>,
    tick: u64,
    connector: ControllerPort,
    change: ControllerChange,
) {
    system
        .coleco_push_inputs(&[(Time::md(tick), ControllerInput { connector, change })])
        .unwrap();
}

fn ram(system: &System<Coleco>, offset: u16) -> u8 {
    system.machine().board().memory().read_ram(offset)
}

/// Clocks from the first fetch at one address to the first at another.
fn clocks(cycles: &[Seen], from: u32, to: u32) -> u64 {
    let fetch = |addr| {
        cycles
            .iter()
            .find(|cycle| cycle.kind == CycleKind::Fetch && cycle.addr == addr)
            .unwrap()
            .grant
    };
    (fetch(to) - fetch(from)) / CLOCK
}

#[test]
fn every_opcode_fetch_pays_one_clock() {
    let firmware = image(&[(
        0,
        &[
            0x00, // $00: NOP
            0xcb, 0x47, // $01: BIT 0,A
            0xdd, 0x21, 0x00, 0x70, // $03: LD IX,$7000
            0xdd, 0xcb, 0x00, 0x46, // $07: BIT 0,(IX+0)
            0x3a, 0x00, 0x70, // $0B: LD A,($7000)
            0x76, // $0E: HALT
        ],
    )]);
    let mut system = power_on(Config::default(), &firmware);
    let cycles = run_to(&mut system, 200 * CLOCK);
    assert_eq!(clocks(&cycles, 0x00, 0x01), 4 + 1);
    assert_eq!(clocks(&cycles, 0x01, 0x03), 8 + 2);
    assert_eq!(clocks(&cycles, 0x03, 0x07), 14 + 2);
    // The displacement and the last byte are reads, not opcode fetches.
    assert_eq!(clocks(&cycles, 0x07, 0x0b), 20 + 2);
    assert_eq!(clocks(&cycles, 0x0b, 0x0e), 13 + 1);
    // HALT repeats a dummy fetch of the next address.
    let halted: Vec<_> = cycles
        .iter()
        .filter(|cycle| cycle.addr == 0x0f)
        .map(|cycle| cycle.grant)
        .collect();
    assert!(halted.len() > 10);
    assert!(halted.windows(2).all(|pair| pair[1] - pair[0] == 5 * CLOCK));
}

#[test]
fn only_a_sound_write_holds_the_processor() {
    let firmware = image(&[(
        0,
        &[
            0x3e, 0x9f, // $00: LD A,$9F
            0xd3, 0xff, // $02: OUT ($FF),A
            0xd3, 0x80, // $04: OUT ($80),A
            0xdb, 0xff, // $06: IN A,($FF)
            0x76, // $08: HALT
        ],
    )]);
    let mut system = power_on(Config::default(), &firmware);
    let cycles = run_to(&mut system, 300 * CLOCK);
    assert_eq!(clocks(&cycles, 0x02, 0x04), 11 + 1 + 32);
    assert_eq!(clocks(&cycles, 0x04, 0x06), 11 + 1);
    assert_eq!(clocks(&cycles, 0x06, 0x08), 11 + 1);
    // The byte lands at the normal end of the write; the hold follows.
    let write = cycles
        .iter()
        .find(|cycle| cycle.kind == CycleKind::IoWrite)
        .unwrap();
    assert_eq!(write.effect - write.grant, 4 * CLOCK);
    assert_eq!(write.end - write.effect, 32 * CLOCK);
    let attenuation = system.machine().board().sound().tone_registers().1[0];
    assert_eq!(attenuation, 0x0f);
}

/// Enables both interrupts and counts them: NMI at `$7000`, INT at `$7001`.
fn counting_firmware() -> Firmware {
    image(&[
        (
            0,
            &[
                0x31, 0x00, 0x74, // LD SP,$7400
                0xaf, // XOR A
                0x32, 0x00, 0x70, // LD ($7000),A
                0x32, 0x01, 0x70, // LD ($7001),A
                0x3e, 0xe0, 0xd3, 0xbf, // register 1 = $E0
                0x3e, 0x81, 0xd3, 0xbf, //
                0xed, 0x56, // IM 1
                0xfb, // EI
                0x18, 0xfe, // JR $
            ],
        ),
        (
            0x38,
            &[
                0xf5, 0x3a, 0x01, 0x70, 0x3c, 0x32, 0x01, 0x70, // count
                // Wait for the pulse to end: DJNZ over at least 40 clocks.
                0x06, 0x08, 0x10, 0xfe, //
                0xf1, 0xfb, 0xc9, // POP AF; EI; RET
            ],
        ),
        (
            0x66,
            &[
                0xf5, 0x3a, 0x00, 0x70, 0x3c, 0x32, 0x00, 0x70, // count
                0xdb, 0xbf, // read the status: releases the line
                0xf1, 0xed, 0x45, // POP AF; RETN
            ],
        ),
    ])
}

#[test]
fn the_video_interrupt_arrives_once_per_field() {
    for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let config = Config {
            profile: BoardProfile::new(Model::ColecoVision, video),
            ..Config::default()
        };
        let mut system = power_on(config, &counting_firmware());
        for field in 1..=4u8 {
            run_to(&mut system, u64::from(field) * video.field_ticks());
            assert_eq!(ram(&system, 0), field);
            assert!(!system.machine().board().nmi_asserted());
        }
        assert_eq!(ram(&system, 1), 0);
    }
}

/// Records transitions of the video chip's `/NMI` line (`run::NMI_RESOURCE`).
#[derive(Default)]
struct NmiEdges(Vec<(u64, bool)>);

impl Observer for NmiEdges {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, resource: u16, apply: &Apply) {
        if resource == 4 {
            self.0.push((apply.at.edge, apply.written != 0));
        }
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl Rewind for NmiEdges {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

/// Enables the video frame interrupt and runs a 20-clock `INC HL; JR -3` loop.
/// Each NMI increments `$7000`, snapshots `HL` to `$7002..$7003`, clears `HL`,
/// reads `$BF` to release `/NMI`, and returns.
fn line_counting_firmware() -> Firmware {
    image(&[
        (
            0,
            &[
                0x31, 0x00, 0x74, // $00: LD SP,$7400
                0xaf, // $03: XOR A
                0x32, 0x00, 0x70, // $04: LD ($7000),A
                0x21, 0x00, 0x00, // $07: LD HL,$0000
                0x3e, 0xe0, 0xd3, 0xbf, // $0A: register 1 = $E0 (display + frame IRQ)
                0x3e, 0x81, 0xd3, 0xbf, // $0E:
                0x23, // $12: INC HL (7 clocks with fetch wait)
                0x18, 0xfd, // $13: JR $0012 (13 clocks with fetch wait)
            ],
        ),
        (
            0x66,
            &[
                0xf5, // $66: PUSH AF
                0x3a, 0x00, 0x70, // $67: LD A,($7000)
                0x3c, // $6A: INC A
                0x32, 0x00, 0x70, // $6B: LD ($7000),A
                0x7d, // $6E: LD A,L
                0x32, 0x02, 0x70, // $6F: LD ($7002),A
                0x7c, // $72: LD A,H
                0x32, 0x03, 0x70, // $73: LD ($7003),A
                0x21, 0x00, 0x00, // $76: LD HL,$0000
                0xdb, 0xbf, // $79: IN A,($BF)
                0xf1, // $7B: POP AF
                0xed, 0x45, // $7C: RETN
            ],
        ),
    ])
}

#[test]
fn synthetic_program_counts_lines_and_interrupts_per_field_in_both_profiles() {
    let firmware = line_counting_firmware();
    let mut loop_counts = [0_u16; 2];
    for (slot, (video, expected_lines)) in [
        (VideoStandard::Ntsc, 262_u16),
        (VideoStandard::Pal, 313_u16),
    ]
    .into_iter()
    .enumerate()
    {
        let config = Config {
            profile: BoardProfile::new(Model::ColecoVision, video),
            ..Config::default()
        };
        let mut system = power_on(config, &firmware);
        let mut recovery = system.slot();
        let mut trace = Inspect::trace(NmiEdges::default(), TableKind::Exact);
        let end = Time::md(4 * video.field_ticks());
        assert_eq!(
            system.run_until(&mut trace, end, &mut recovery),
            RunOutcome::Reached(end)
        );

        let rising: Vec<u64> = trace
            .obs
            .0
            .iter()
            .filter_map(|&(tick, high)| high.then_some(tick))
            .collect();
        let falling = trace.obs.0.iter().filter(|&&(_, high)| !high).count();

        assert_eq!(rising.len(), 4, "{video:?} rising edges");
        assert_eq!(falling, 4, "{video:?} falling edges");
        assert_eq!(ram(&system, 0), 4, "{video:?} guest NMI count");
        assert_eq!(rising[0], timing::FRAME_INTERRUPT_TICK, "{video:?}");
        for pair in rising.windows(2) {
            let delta = pair[1] - pair[0];
            assert_eq!(delta, video.field_ticks(), "{video:?} field ticks");
            assert_eq!(
                delta / u64::from(timing::LINE_TICKS),
                u64::from(expected_lines),
                "{video:?} lines per field"
            );
        }
        assert_eq!(
            system.machine().board().video().next_dot(),
            (4 * video.field_ticks(), 0, 0),
            "{video:?} wrap"
        );
        assert!(!system.machine().board().nmi_asserted());

        // Guest loop count over a full field: (lines * 228 - handler) / 20.
        // Handler is 11 (NMI ack) + 133 (instructions) = 144 clocks.
        let seen = u16::from_le_bytes([ram(&system, 2), ram(&system, 3)]);
        let expected = u16::try_from((u64::from(expected_lines) * 228 - 144) / 20).unwrap();
        assert!(
            seen.abs_diff(expected) <= 2,
            "{video:?}: saw {seen} iterations, expected ~{expected}"
        );
        loop_counts[slot] = seen;
    }
    // 51 extra PAL lines at 228 clocks/line and 20 clocks/iteration ≈ 581.
    assert!((580..=583).contains(&(loop_counts[1] - loop_counts[0])));
}

#[test]
fn a_turning_roller_interrupts_the_processor() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::Empty,
            PortDevice::SuperAction(SuperAction::RELEASED),
        ]),
        ..Config::default()
    };
    let mut system = power_on(config, &counting_firmware());
    for step in 1..=16u64 {
        push(
            &mut system,
            step * 100_003,
            ControllerPort::Two,
            ControllerChange::Step { forward: true },
        );
    }
    run_to(&mut system, 17 * 100_003);
    // Four steps to a pulse.
    assert_eq!(ram(&system, 1), 4);
}

/// Reaches every kind of cycle in a loop, with the video interrupt on.
fn busy_firmware() -> Firmware {
    image(&[
        (
            0,
            &[
                0x31, 0x00, 0x74, // LD SP,$7400
                0x3e, 0xe0, 0xd3, 0xbf, // register 1 = $E0
                0x3e, 0x81, 0xd3, 0xbf, //
                0xdd, 0x21, 0x10, 0x70, // $0B: LD IX,$7010
                0x3e, 0x95, 0xd3, 0xff, // $0F: sound write
                0xdd, 0xcb, 0x00, 0xc6, // $13: SET 0,(IX+0)
                0xd3, 0x51, // $17: module sound data
                0xdb, 0xfc, // $19: controller one
                0xdd, 0x34, 0x01, // $1B: INC (IX+1)
                0x18, 0xeb, // $1E: JR $0B
            ],
        ),
        (0x66, &[0xf5, 0xdb, 0xbf, 0xf1, 0xed, 0x45]),
    ])
}

/// Save at a cut, by slot and by file, then compare both continuations with
/// the run that never stopped.
fn check_cut(config: Config, firmware: &Firmware, cut: u64, end: u64, expected: StateHash) {
    let system = power_on(config, firmware);
    check_cut_of(system, config, firmware, cut, end, expected);
}

/// The same for a console that already has changes queued.
fn check_cut_of(
    mut system: System<Coleco>,
    config: Config,
    firmware: &Firmware,
    cut: u64,
    end: u64,
    expected: StateHash,
) {
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot: Slot<Machine> = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.coleco_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.coleco_save_file(&mut file, &mut scratch).unwrap();
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(system.cut(), Time::md(cut));
    assert_eq!(hash(&mut system), at_cut);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = power_on(config, firmware);
    let mut directory = Directory::new(entries);
    fresh
        .coleco_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::md(cut));
    run_to(&mut fresh, end);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");
}

#[test]
fn a_cut_anywhere_in_a_cycle_restores_identically() {
    let firmware = busy_firmware();
    let config = Config {
        expansion: Expansion::SuperGameModule,
        ..Config::default()
    };
    let end = 1_500 * CLOCK;
    let mut whole = power_on(config, &firmware);
    let cycles = run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let first = |kind, addr| {
        *cycles
            .iter()
            .find(|cycle| cycle.kind == kind && cycle.addr & 0xff == addr)
            .unwrap()
    };
    let sound = first(CycleKind::IoWrite, 0xff);
    let prefix = first(CycleKind::Fetch, 0x13);
    let second = first(CycleKind::Fetch, 0x14);
    assert_eq!(second.grant, prefix.end);
    let mut cuts = vec![
        // Inside the hold of a sound write, and at both of its ends.
        sound.effect,
        sound.effect + 1,
        sound.effect + 16 * CLOCK + 7,
        sound.end - CLOCK,
        sound.end - 1,
        sound.end,
        // Between the two prefix fetches of `DD CB`.
        second.grant,
        second.grant + 1,
    ];
    // Every clock of an opcode fetch, on and off the clock edge.
    for clock in 0..=u64::from(FETCH_CLOCKS) {
        cuts.extend([
            prefix.grant + clock * CLOCK,
            prefix.grant + clock * CLOCK + 1,
        ]);
    }
    for cut in cuts {
        check_cut(config, &firmware, cut, end, expected);
    }
}

#[test]
fn cuts_around_both_interrupts_restore_identically() {
    let firmware = counting_firmware();
    let config = Config::default();
    let frame = u64::from(timing::ACTIVE_LINES) * u64::from(timing::LINE_TICKS);
    let end = frame + 400 * CLOCK;
    let mut whole = power_on(config, &firmware);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for offset in [0, 1, 29, 30, 31, 45, 100, 1_000] {
        check_cut(config, &firmware, frame + offset, end, expected);
    }
}

#[test]
fn an_interrupt_pulse_survives_a_restore() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::SuperAction(SuperAction::RELEASED),
            PortDevice::Empty,
        ]),
        ..Config::default()
    };
    let start = 200_000;
    let release = start + board::INT_PULSE_TICKS;
    let end = start + 100_000;
    let fire = |system: &mut System<Coleco>| {
        run_to(system, start);
        for _ in 0..4 {
            push(
                system,
                start,
                ControllerPort::One,
                ControllerChange::Step { forward: true },
            );
        }
    };
    let mut whole = power_on(config, &counting_firmware());
    fire(&mut whole);
    run_to(&mut whole, end);
    assert_eq!(ram(&whole, 1), 1);
    let expected = hash(&mut whole);
    for cut in [start, start + 1, release - 1, release, release + 1] {
        let mut system = power_on(config, &counting_firmware());
        fire(&mut system);
        run_to(&mut system, cut);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected);
        system.load(&mut slot).unwrap();
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "restored at {cut}");
    }
}

#[test]
fn observation_does_not_change_the_machine() {
    let firmware = busy_firmware();
    let end = 50_000;
    let mut traced = power_on(Config::default(), &firmware);
    run_to(&mut traced, end);
    let mut played = power_on(Config::default(), &firmware);
    let mut recovery = played.slot();
    let at = Time::md(end);
    assert!(matches!(
        played.run_until(&mut top_core::Play, at, &mut recovery),
        RunOutcome::Reached(reached) if reached == at
    ));
    assert_eq!(hash(&mut played), hash(&mut traced));
}

/// Reads the joystick half of connector one for ever.
fn polling_firmware() -> Firmware {
    image(&[(
        0,
        &[
            0xd3, 0xc0, // $00: OUT ($C0),A
            0xdb, 0xfc, // $02: IN A,($FC)
            0x18, 0xfc, // $04: JR $02
        ],
    )])
}

#[test]
fn a_change_reaches_the_port_at_its_tick() {
    let mut pressed = HandController::RELEASED;
    pressed.set_direction(Direction::Up, true);
    let levels = |hand| {
        ControllerChange::Levels(ControllerLevels {
            hand,
            ..ControllerLevels::default()
        })
    };
    let mut plain = power_on(Config::default(), &polling_firmware());
    let reads: Vec<Seen> = run_to(&mut plain, 400 * CLOCK)
        .into_iter()
        .filter(|cycle| cycle.kind == CycleKind::IoRead)
        .collect();
    assert!(reads.len() > 8);
    // One tick after a sample, exactly at one, and one tick before one.
    for (press, first) in [
        (reads[3].effect + 1, 4),
        (reads[3].effect, 3),
        (reads[3].effect - 1, 3),
    ] {
        let mut system = power_on(Config::default(), &polling_firmware());
        push(
            &mut system,
            reads[6].effect,
            ControllerPort::One,
            levels(HandController::RELEASED),
        );
        push(&mut system, press, ControllerPort::One, levels(pressed));
        let seen = run_to(&mut system, 400 * CLOCK)
            .into_iter()
            .filter(|cycle| cycle.kind == CycleKind::IoRead);
        for (index, cycle) in seen.enumerate() {
            let expected = if (first..6).contains(&index) {
                0x7e
            } else {
                0x7f
            };
            assert_eq!(
                cycle.data & 0xff,
                expected,
                "read {index}, press at {press}"
            );
        }
    }
}

#[test]
fn a_set_speed_does_not_depend_on_the_cuts() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::SuperAction(SuperAction::RELEASED),
            PortDevice::Empty,
        ]),
        ..Config::default()
    };
    let turn = |system: &mut System<Coleco>| {
        push(
            system,
            0,
            ControllerPort::One,
            ControllerChange::Speed(4_000),
        );
        push(
            system,
            900_000,
            ControllerPort::One,
            ControllerChange::Speed(-1_700),
        );
        push(
            system,
            1_500_000,
            ControllerPort::One,
            ControllerChange::Speed(0),
        );
    };
    let firmware = counting_firmware();
    // 40 steps in just under 1,611,000 ticks fall ten times.
    let mut steady = power_on(config, &firmware);
    push(
        &mut steady,
        0,
        ControllerPort::One,
        ControllerChange::Speed(4_000),
    );
    run_to(&mut steady, 1_650_000);
    assert_eq!(ram(&steady, 1), 10);

    let end = 1_800_000;
    let mut whole = power_on(config, &firmware);
    turn(&mut whole);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    let mut cut = power_on(config, &firmware);
    turn(&mut cut);
    for part in 1..=23 {
        run_to(&mut cut, part * 77_777);
    }
    run_to(&mut cut, end);
    assert_eq!(hash(&mut cut), expected);
    for at in [450_000, 899_999, 900_000, 900_001, 1_400_000] {
        let mut system = power_on(config, &firmware);
        turn(&mut system);
        run_to(&mut system, at);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        run_to(&mut system, end);
        system.load(&mut slot).unwrap();
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "restored at {at}");
    }
}

#[test]
fn every_unit_can_be_plugged_in() {
    use ControllerKind::{Driving, Empty, Hand, Roller, SuperAction};
    let ports = [ControllerPort::One, ControllerPort::Two];
    let mut system = power_on(Config::default(), &polling_firmware());
    let steps = [
        (0, Driving, [Driving, Hand]),
        (1, SuperAction, [Driving, SuperAction]),
        (1, Roller, [Roller, Roller]),
        (0, Hand, [Hand, Empty]),
        (0, Empty, [Empty, Empty]),
    ];
    for (tick, (connector, kind, after)) in (0..).step_by(1_000).zip(steps) {
        push(
            &mut system,
            tick,
            ports[connector],
            ControllerChange::Attach(kind),
        );
        assert_eq!(ports.map(|port| system.coleco_controller(port)), after);
        run_to(&mut system, tick + 1);
        assert_eq!(ports.map(|port| system.coleco_controller(port)), after);
    }
}

#[test]
fn a_refused_batch_changes_nothing() {
    let mut system = power_on(Config::default(), &polling_firmware());
    run_to(&mut system, 1_000);
    let before = hash(&mut system);
    let input = ControllerInput {
        connector: ControllerPort::One,
        change: ControllerChange::Attach(ControllerKind::Empty),
    };
    let good = (Time::md(1_000), input);
    assert_eq!(
        system.coleco_push_inputs(&[good, (Time::md(999), input)]),
        Err(InputError::Time)
    );
    assert_eq!(
        system.coleco_push_inputs(&[good, (Time::md(u64::MAX), input)]),
        Err(InputError::Time)
    );
    assert_eq!(
        system.coleco_push_inputs(&[good; INPUT_CAPACITY + 1]),
        Err(InputError::QueueFull)
    );
    assert_eq!(hash(&mut system), before);
    assert_eq!(system.coleco_push_inputs(&[good; INPUT_CAPACITY]), Ok(()));
}

#[path = "reset_tests.rs"]
mod reset;
