// SPDX-License-Identifier: MPL-2.0
//! XL/XE execution witnesses using a project-authored reset program.

use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Retain, Span},
};
use top_core::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind, run::StopWorkspace,
};
use top_machine_a8::{
    A8, A8Ext, BoardProfile, BusMaster, Config, ConsoleInput, ConsoleKey, Machine, Model,
    RomImages, VideoStandard,
};
use top_state::Slot;
use top_time::Time;

const END: u64 = 160_001;

// Start in the OS mapping, select a 130XE bank for CPU and then for ANTIC.
// Write the base view separately and give ANTIC a one-row display list.
fn program() -> RomImages {
    let mut os = vec![0xea; 0x4000];
    let mut code = vec![0x78]; // SEI
    for (address, value) in [
        (0xd303_u16, 0x00), // Select DDRB.
        (0xd301, 0xff),
        (0xd303, 0x04), // Select ORB.
        (0xd301, 0xe3), // CPU bank 3, ANTIC base.
        (0x4000, 0x5a),
        (0xd301, 0xd3), // CPU base, ANTIC bank 3.
        (0x4000, 0x11),
        (0x3000, 0x42), // Mode 2 with LMS at $4000.
        (0x3001, 0x00),
        (0x3002, 0x40),
        (0x3003, 0x41), // Jump and wait for vertical blank.
        (0x3004, 0x00),
        (0x3005, 0x30),
        (0xd402, 0x00),
        (0xd403, 0x30),
        (0xd400, 0x22),
        (0xd01f, 0x08), // Enable the console speaker source.
        (0x0080, 0x42), // Completion marker.
    ] {
        let [lo, hi] = address.to_le_bytes();
        code.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
    }
    code.extend([0xd0, 0xfe]); // BNE to this instruction, with Z clear.
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

fn system(instance: u64, standard: VideoStandard) -> System<A8> {
    let mut config = Config {
        profile: BoardProfile::new(Model::Atari130Xe, standard, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    A8::power_on(config, program(), NonZeroU64::new(instance).unwrap()).unwrap()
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

fn peek(machine: &System<A8>, bus: BusMaster, address: u16) -> u8 {
    machine
        .machine()
        .peek(bus, machine.cut().edge, address)
        .value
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
fn sally_program_switches_the_cpu_and_real_antic_fetches_to_distinct_ram() {
    let mut machine = system(1, VideoStandard::Ntsc);
    let mut recovery = machine.slot();
    run(&mut machine, &mut recovery, END, &mut ());
    assert_eq!(peek(&machine, BusMaster::Cpu, 0x0080), 0x42);
    assert_eq!(machine.machine().cpu_registers().a, 0x42);
    assert_eq!(peek(&machine, BusMaster::Cpu, 0x4000), 0x11);
    assert_eq!(peek(&machine, BusMaster::Antic, 0x4000), 0x5a);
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
        assert!(output == split_output);
        split.load(&mut checkpoint).unwrap();
        split_output.resume(prefix);

        for tick in [315, 316, 700, 701, 5_129, 10_251, END] {
            run(&mut split, &mut split_recovery, tick, &mut split_output);
        }
        assert!(!output.raster.is_empty());
        assert!(output.pcm.iter().any(|(_, frame)| *frame != [0; 2]));
        assert!(output == split_output);
        let (mut scratch, mut cache) = straight.hash_tools();
        let hash = straight.state_hash(&mut scratch, &mut cache).unwrap();
        let (mut scratch, mut cache) = split.hash_tools();
        assert_eq!(split.state_hash(&mut scratch, &mut cache), Ok(hash));
        assert_eq!(peek(&split, BusMaster::Cpu, 0xd01f) & 1, 0);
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
    fn rewind(&mut self, _: &()) {}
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
    assert_eq!(peek(&machine, BusMaster::Cpu, 0x80), 0);

    let mut straight_output = Capture::default();
    let mut straight_recovery = straight.slot();
    run(
        &mut straight,
        &mut straight_recovery,
        cut.edge,
        &mut straight_output,
    );
    assert!(straight_output == output);
    run(&mut machine, &mut recovery, END, &mut output);
    run(
        &mut straight,
        &mut straight_recovery,
        END,
        &mut straight_output,
    );
    assert!(straight_output == output);
    assert_eq!(peek(&machine, BusMaster::Cpu, 0x80), 0x42);
}

#[test]
fn reset_preserves_the_original_field_target_and_reports_retiming() {
    let mut machine = system(1, VideoStandard::Ntsc);
    let mut recovery = machine.slot();
    let original = machine.a8_field_target().unwrap();
    assert_eq!(original.target, Time::md(2_544_480));
    machine
        .a8_console(
            Time::md(10_001),
            ConsoleInput {
                key: ConsoleKey::Reset,
                pressed: true,
            },
        )
        .unwrap();
    run(&mut machine, &mut recovery, 10_080, &mut ());
    assert_eq!(peek(&machine, BusMaster::Antic, 0x4000), 0x5a);
    run(&mut machine, &mut recovery, 10_081, &mut ());
    assert_eq!(peek(&machine, BusMaster::Antic, 0x4000), 0x11);
    assert_eq!(peek(&machine, BusMaster::Cpu, 0x80), 0x42);
    assert_eq!(machine.machine().beam().line, 0);
    run(&mut machine, &mut recovery, original.target.edge, &mut ());
    let info = machine.a8_field_info(original).unwrap();
    assert!(!info.complete && !info.aligned);
    assert_eq!(
        machine.a8_field_target().unwrap().target,
        Time::md(2_554_560)
    );
}
