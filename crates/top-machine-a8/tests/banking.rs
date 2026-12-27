// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS execution witnesses using a project-authored reset program.

use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_cart::a8::{Scheme, resolve};
use top_core::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind, run::StopWorkspace,
};
use top_machine_a8::{
    A8, A8Ext, BoardProfile, Config, ConsoleInput, ConsoleKey, ControllerChange, ControllerInput,
    ControllerKind, KeyboardInput, Machine, MatrixKey, Model, Paddle, RomImages, VideoStandard,
    Xg1Levels,
};
use top_state::{Slot, StateHash};
use top_time::Time;

const END: u64 = 160_001;

// Start in the OS mapping, write the RAM beneath the built-in game, then
// select the game and point ANTIC at the mapped window.
fn program(extra_writes: &[(u16, u8)]) -> RomImages {
    let mut os = vec![0xea; 0x4000];
    let mut code = vec![0x78]; // SEI
    for (address, value) in [
        (0xd303_u16, 0x04), // Set ORB while DDRB is still input.
        (0xd301, 0xff),
        (0xd303, 0x00), // Set DDRB.
        (0xd301, 0xff),
        (0xd303, 0x04), // Re-select ORB.
        (0xa000, 0x11), // RAM while DDRB drives the cold mapping.
        (0xd301, 0xbf), // Map the built-in game over RAM.
        (0x3000, 0x42), // Mode 2 with LMS at $A000.
        (0x3001, 0x00),
        (0x3002, 0xa0),
        (0x3003, 0x41), // Jump and wait for vertical blank.
        (0x3004, 0x00),
        (0x3005, 0x30),
        (0xd402, 0x00),
        (0xd403, 0x30),
        (0xd400, 0x22),
        (0xd01f, 0x08), // Enable the console speaker source.
    ]
    .into_iter()
    .chain(extra_writes.iter().copied())
    .chain([(0x0080, 0x42)])
    // Completion marker and clear Z for the loop.
    {
        let [lo, hi] = address.to_le_bytes();
        code.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
    }
    code.extend([0xd0, 0xfe]); // BNE to this instruction, with Z clear.
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        game: Some(vec![0x5a; 0x2000].into()),
        ..RomImages::default()
    }
}

fn system(instance: u64, standard: VideoStandard) -> System<A8> {
    boot(instance, standard, program(&[]))
}

fn boot(instance: u64, standard: VideoStandard, rom: RomImages) -> System<A8> {
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, standard, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    A8::power_on(config, rom, NonZeroU64::new(instance).unwrap()).unwrap()
}

fn run(
    machine: &mut System<A8>,
    recovery: &mut Slot<Machine>,
    tick: u64,
    output: &mut impl FrameSink,
) {
    let time = Time::md(tick);
    assert!(
        matches!(machine.run_a8_with_output(&mut Play, time, recovery, output), RunOutcome::Reached(cut) if cut == time)
    );
}

fn peek(machine: &System<A8>, address: u16) -> u8 {
    machine.machine().peek(machine.cut().edge, address).value
}

fn state_hash(machine: &mut System<A8>) -> StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Capture {
    raster: Vec<(u16, u64, u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.raster_span(span.start, span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.raster
            .extend(codes.iter().enumerate().map(|(index, code)| {
                (
                    span.raster,
                    origin,
                    span.start + index as u64 * span.period,
                    *code,
                )
            }));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(index, frame)| (batch.first + index as u64, *frame)),
        );
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.raster.len(), self.pcm.len())
    }

    fn resume(&mut self, (video, audio): Self::Mark) {
        self.raster.truncate(video);
        self.pcm.truncate(audio);
    }
}

fn console_events(machine: &mut System<A8>) {
    for pressed in [false, true] {
        machine
            .a8_console(
                Time::md(700),
                ConsoleInput {
                    key: ConsoleKey::Start,
                    pressed,
                },
            )
            .unwrap();
    }
}

#[test]
fn real_antic_fetches_follow_sally_portb_writes() {
    let mut machine = system(1, VideoStandard::Ntsc);
    let mut recovery = machine.slot();
    run(&mut machine, &mut recovery, END, &mut ());
    assert_eq!(peek(&machine, 0x0080), 0x42);
    assert_eq!(machine.machine().cpu_registers().a, 0x42);
    assert_eq!(peek(&machine, 0xa000), 0x5a);
    assert_eq!(machine.machine().line_buffer()[0], 0x5a);
}

#[test]
fn continuous_split_and_restored_mid_cycle_have_equal_raster_pcm_and_state() {
    for standard in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let mut straight = system(1, standard);
        let mut split = system(2, standard);
        let mut output = Capture::default();
        let mut split_output = Capture::default();
        let mut recovery = straight.slot();
        let mut split_recovery = split.slot();
        let mut checkpoint = split.slot();
        console_events(&mut straight);
        console_events(&mut split);
        run(&mut straight, &mut recovery, END, &mut output);

        for tick in [1, 22, 23, 45, 46, 89, 90, 91, 271] {
            run(&mut split, &mut split_recovery, tick, &mut split_output);
        }
        // SALLY has a granted slot whose phi2 effect is pending. The even
        // GTIA word also still straddles the cut. Replay the future contacts.
        let prefix = split_output.mark();
        split.save(&mut checkpoint).unwrap();
        run(&mut split, &mut split_recovery, END, &mut split_output);
        assert_eq!(output, split_output);
        split.load(&mut checkpoint).unwrap();
        split_output.resume(prefix);

        for tick in [315, 316, 700, 701, 5_129, 10_251, END] {
            run(&mut split, &mut split_recovery, tick, &mut split_output);
        }
        assert!(!output.raster.is_empty());
        assert!(output.pcm.iter().any(|(_, frame)| *frame != [0; 2]));
        assert_eq!(output, split_output);
        let (mut scratch, mut cache) = straight.hash_tools();
        let hash = straight.state_hash(&mut scratch, &mut cache).unwrap();
        let (mut scratch, mut cache) = split.hash_tools();
        assert_eq!(split.state_hash(&mut scratch, &mut cache), Ok(hash));
        assert_eq!(peek(&split, 0xd01f) & 1, 0);
    }
}

struct Eager;

impl Observer for Eager {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for Eager {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

fn with_live_audio_inputs(instance: u64, standard: VideoStandard, change: u64) -> System<A8> {
    let mut machine = boot(
        instance,
        standard,
        program(&[
            (0xd20f, 3),    // Enable keyboard scanning.
            (0xd20e, 0x40), // Enable keyboard IRQ.
            (0xd208, 0x40), // Fast channel 1.
            (0xd200, 127),
            (0xd201, 0xaf),
            (0xd209, 0),
            (0xd20b, 0), // Start a slow POT scan.
        ]),
    );
    for (tick, input) in [
        (700, KeyboardInput::Connected(true)),
        (
            701,
            KeyboardInput::Key {
                key: MatrixKey::A,
                pressed: true,
            },
        ),
        (
            change,
            KeyboardInput::Key {
                key: MatrixKey::A,
                pressed: false,
            },
        ),
        (
            change + 2,
            KeyboardInput::Key {
                key: MatrixKey::C,
                pressed: true,
            },
        ),
        (change + 333, KeyboardInput::Connected(false)),
        (change + 2_179, KeyboardInput::Connected(true)),
    ] {
        machine.a8_keyboard(Time::md(tick), input).unwrap();
    }
    for (tick, device) in [
        (0, ControllerChange::attach(ControllerKind::Paddles)),
        (
            1,
            ControllerChange::paddles(
                [Paddle {
                    position: 228,
                    pressed: false,
                }; 2],
            ),
        ),
        (
            change,
            ControllerChange::paddles(
                [Paddle {
                    position: 107,
                    pressed: false,
                }; 2],
            ),
        ),
    ] {
        machine
            .a8_controller(
                Time::md(tick),
                ControllerInput {
                    port: 0,
                    change: device,
                },
            )
            .unwrap();
    }
    console_events(&mut machine);
    machine
}

#[test]
fn xegs_scrolled_text_and_slow_timer_visits_match_exact_on_both_grids() {
    const LINE: u64 = 114 * 90;
    for standard in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let rig = |instance| {
            let rom = program(&[
                (0x3000, 0x72), // Mode 2 LMS with both scroll bits
                (0xd404, 5),
                (0xd405, 3),
                (0xd409, 0xa0), // The mapped game supplies names and glyphs.
                (0xd400, 0x23),
                (0xd017, 0x0e),
                (0xd018, 0x46),
                (0xd000, 63),
                (0xd004, 64),
                (0xd00d, 0xff),
                (0xd011, 3),
                (0xd01b, 0x11),
                (0xd01e, 0), // Clear power-on collisions.
                (0xd20f, 3),
                (0xd208, 0x40),
                (0xd200, 127),
                (0xd201, 0xaf),
                (0xd209, 0),
            ]);
            let machine = boot(instance, standard, rom);
            (machine.slot(), machine, Capture::default())
        };
        let (mut recovery, mut play, mut actual) = rig(1);
        let (mut exact_recovery, mut model, mut expected) = rig(2);
        let mut inspect = Inspect::trace(Eager, TableKind::Exact);
        let hit = 8 * LINE + 64 * 45;
        for tick in [hit - 1, hit, hit + 1, 9 * LINE + 1, 14 * LINE, 48 * LINE] {
            run(&mut play, &mut recovery, tick, &mut actual);
            let target = Time::md(tick);
            assert_eq!(
                model.run_a8_with_output(&mut inspect, target, &mut exact_recovery, &mut expected),
                RunOutcome::Reached(target)
            );
            assert_eq!(actual, expected, "{standard:?} at {tick}");
            assert_eq!(state_hash(&mut play), state_hash(&mut model));
        }
        assert_eq!(peek(&play, 0xd008) & 1, 1);
        assert!(actual.pcm.iter().any(|(_, frame)| frame[0] != 0));
    }
}

#[test]
fn batched_audio_matches_odd_cuts_and_observation_with_live_inputs() {
    for standard in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let change = standard.field_ticks() / 2 + 1;
        let end = change + 490_001;
        let rig = |instance| {
            let machine = with_live_audio_inputs(instance, standard, change);
            (machine.slot(), machine, Capture::default())
        };
        let (mut recovery, mut play, mut expected) = rig(1);
        run(&mut play, &mut recovery, end, &mut expected);
        assert!(!expected.raster.is_empty());
        assert!(expected.pcm.iter().any(|(_, frame)| *frame != [0; 2]));
        let hash = state_hash(&mut play);

        let (mut recovery, mut split, mut output) = rig(2);
        for tick in (1..change).step_by(4_006) {
            run(&mut split, &mut recovery, tick, &mut output);
        }
        run(&mut split, &mut recovery, change, &mut output);
        assert_ne!(
            peek(&split, 0xd208) & 3,
            0,
            "POT scan still tracking at the input change"
        );
        for tick in (change + 2..end).step_by(2_002).chain([end]) {
            run(&mut split, &mut recovery, tick, &mut output);
        }
        assert_eq!(output, expected);
        assert_eq!(state_hash(&mut split), hash);

        let (mut recovery, mut observed, mut output) = rig(3);
        let mut inspect = Inspect::trace(Eager, TableKind::Exact);
        let target = Time::md(end);
        assert_eq!(
            observed.run_a8_with_output(&mut inspect, target, &mut recovery, &mut output),
            RunOutcome::Reached(target)
        );
        assert_eq!(output, expected);
        assert_eq!(state_hash(&mut observed), hash);
    }
}

fn switched_cartridge_with_light_gun(standard: VideoStandard) -> System<A8> {
    let mut code = vec![0x78]; // SEI
    for (address, value) in [
        (0xd20f_u16, 3), // Enable POKEY clocks.
        (0xd200, 17),
        (0xd201, 0xaf),
        (0xd01a, 0x0e), // Bright background for the gun.
    ] {
        let [lo, hi] = address.to_le_bytes();
        code.extend([0xa9, value, 0x8d, lo, hi]);
    }
    let [lo, hi] = (0xd800 + u16::try_from(code.len()).unwrap()).to_le_bytes();
    code.extend([
        0x8d, 0x08, 0xd5, // Unmap the cartridge.
        0xad, 0x00, 0xa0, 0x85, 0x80, // The next data read sees RAM.
        0x8d, 0x03, 0xd5, // Map bank 3.
        0xad, 0x00, 0xa0, 0x85, 0x81, // The next data read sees bank 3.
        0x4c, lo, hi,
    ]);

    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let rom = RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    };
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, standard, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    let scheme = Scheme::Williams64;
    let mut bytes = vec![0x40; scheme.geometry().bytes];
    bytes[0x6000..0x8000].fill(0x43);
    let cart = resolve(&bytes, Some(scheme.cart_type()), &[]).unwrap();
    let mut machine = A8::power_on_with_cartridge(config, rom, &cart, NonZeroU64::MIN).unwrap();
    for change in [
        ControllerChange::attach(ControllerKind::LightGun),
        ControllerChange::light_gun(Xg1Levels::new(Some([128, 8]), true).unwrap()),
    ] {
        machine
            .a8_controller(Time::md(0), ControllerInput { port: 0, change })
            .unwrap();
    }
    machine
}

#[test]
fn coalesced_slots_match_every_split_cut_with_a_banked_cart_and_light_gun() {
    const SLOT: u64 = 90;
    const LINE: u64 = SLOT * 114;
    const START: u64 = 9 * LINE;
    const END: u64 = 13 * LINE;
    const PEN_EDGE: u64 = 10 * LINE + 171 * 45;
    for standard in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let mut play = switched_cartridge_with_light_gun(standard);
        let mut split = switched_cartridge_with_light_gun(standard);
        let mut inspect = Inspect::trace(Eager, TableKind::Exact);
        let mut checkpoint = play.slot();
        let mut play_recovery = play.slot();
        let mut split_recovery = split.slot();
        let (mut play_scratch, mut play_cache) = play.hash_tools();
        let (mut split_scratch, mut split_cache) = split.hash_tools();
        let mut played = Capture::default();
        let mut traced = Capture::default();
        let mut trace_to = |split: &mut System<A8>, tick, output: &mut Capture| {
            let cut = Time::md(tick);
            assert_eq!(
                split.run_a8_with_output(&mut inspect, cut, &mut split_recovery, output),
                RunOutcome::Reached(cut)
            );
        };
        run(&mut play, &mut play_recovery, START, &mut played);
        trace_to(&mut split, START, &mut traced);
        assert_eq!(played, traced);
        assert_eq!(peek(&split, 0xd40c), 0);

        let mut saw_coalesced_mapping = false;
        for opening in (START..END).step_by(usize::try_from(SLOT).unwrap()) {
            play.save(&mut checkpoint).unwrap();
            let prefix = played.mark();
            let before = peek(&play, 0xd013);
            // Work falls only on the two half-slot edges. Cut on each edge and
            // on both sides of it.
            for tick in [1, 44, 45, 46, 89, 90].map(|offset| opening + offset) {
                play.load(&mut checkpoint).unwrap();
                played.resume(prefix);
                run(&mut play, &mut play_recovery, tick, &mut played);
                trace_to(&mut split, tick, &mut traced);
                assert_eq!(
                    play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
                    split
                        .state_hash(&mut split_scratch, &mut split_cache)
                        .unwrap(),
                    "{standard:?} at tick {tick}"
                );
                assert_eq!(&played.raster[prefix.0..], &traced.raster[prefix.0..]);
                assert_eq!(&played.pcm[prefix.1..], &traced.pcm[prefix.1..]);
                if tick == PEN_EDGE + 1 {
                    assert_eq!(peek(&play, 0xd40c), 171);
                    assert_eq!(peek(&play, 0xd40d), 5);
                }
            }
            // Cycles 10–24 are ordinary and ready with DMA disabled. The
            // coalesced line sample checks that the write has published its
            // pins already, and the same slot shows the new TRIG3 and map.
            if (10..=24).contains(&(opening % LINE / SLOT)) {
                let after = peek(&play, 0xd013);
                if before != after {
                    saw_coalesced_mapping = true;
                    assert_eq!(peek(&play, 0xa000), if after == 0 { 0 } else { 0x43 });
                }
            }
        }
        assert!(saw_coalesced_mapping);
        assert_eq!([peek(&play, 0x80), peek(&play, 0x81)], [0, 0x43]);
    }
}

struct WriteStop;

impl Observer for WriteStop {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if matches!(
            event,
            ProbeEvent::Before {
                addr: 0x80,
                kind: CycleKind::Write,
                ..
            }
        ) && !resumed
        {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for WriteStop {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

#[test]
fn stoppable_run_retains_the_exclusive_prefix_and_resumes_once() {
    let mut machine = system(1, VideoStandard::Ntsc);
    let mut straight = system(2, VideoStandard::Ntsc);
    let mut recovery = machine.slot();
    let mut equality = machine.slot();
    let mut output = Capture::default();
    let mut inspect = Inspect::trace(WriteStop, TableKind::Exact);
    inspect.stopping = true;
    let RunOutcome::Stopped { cut, stops } = machine.run_a8_stoppable(
        &mut inspect,
        Time::md(END),
        StopWorkspace {
            recovery: &mut recovery,
            equality: &mut equality,
            receipts: None,
        },
        &mut output,
    ) else {
        panic!("write probe did not stop");
    };
    assert_eq!(stops.len(), 1);
    assert_eq!(cut, machine.cut());
    assert_eq!(peek(&machine, 0x80), 0);

    let mut straight_output = Capture::default();
    let mut straight_recovery = straight.slot();
    run(
        &mut straight,
        &mut straight_recovery,
        cut.edge,
        &mut straight_output,
    );
    assert_eq!(straight_output, output);
    run(&mut machine, &mut recovery, END, &mut output);
    run(
        &mut straight,
        &mut straight_recovery,
        END,
        &mut straight_output,
    );
    assert_eq!(straight_output, output);
    assert_eq!(peek(&machine, 0x80), 0x42);
}

#[test]
fn reset_preserves_the_original_field_target_and_reports_retiming() {
    let mut machine = system(1, VideoStandard::Ntsc);
    let mut recovery = machine.slot();
    let original = machine.a8_field_target().unwrap();
    assert_eq!(original.target, Time::md(2_544_480));
    machine
        .a8_console(
            Time::md(20_001),
            ConsoleInput {
                key: ConsoleKey::Reset,
                pressed: true,
            },
        )
        .unwrap();
    run(&mut machine, &mut recovery, 20_070, &mut ());
    assert_eq!(peek(&machine, 0xa000), 0x5a);
    run(&mut machine, &mut recovery, 20_071, &mut ());
    assert_eq!(peek(&machine, 0xa000), 0x11);
    assert_eq!(peek(&machine, 0x80), 0x42);
    assert_eq!(machine.machine().beam().line, 0);
    run(&mut machine, &mut recovery, original.target.edge, &mut ());
    let info = machine.a8_field_info(original).unwrap();
    assert!(!info.complete && !info.aligned);
    assert_eq!(
        machine.a8_field_target().unwrap().target,
        Time::md(2_564_550)
    );
}
