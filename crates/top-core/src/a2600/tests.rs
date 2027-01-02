// SPDX-License-Identifier: MPL-2.0
extern crate std;
use alloc::{vec, vec::Vec};

use super::*;
use crate::{Flow, Inspect, Observer, Rewind, RuleMatch, StopSite};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FALL: u64 = 3 * LINE_TICKS + 5 * CPU_TICKS;
const RSYNC: u64 = FALL + 6 * CPU_TICKS;

const FIRST_FORCED: u64 = RSYNC + CPU_TICKS + 674 * LINE_TICKS;

// timer.s, grouped by the three INTIM reads and the reload on wrap.
const TIMER_CODE: &[u8] = &[
    0xa9, 4, 0x8d, 0x94, 2, 0xad, 0x84, 2, 0x85, 0x80, 0xad, 0x85, 2, 0x85, 0x81, 0xa9, 3, 0x8d,
    0x94, 2, 0xad, 0x84, 2, 0x85, 0x82, 0xad, 0x85, 2, 0x85, 0x83, 0xa9, 2, 0x8d, 0x94, 2, 0xad,
    0x84, 2, 0x85, 0x84, 0xad, 0x85, 2, 0x85, 0x85, 0xa9, 3, 0xa2, 0x55, 0x8d, 0x94, 2, 0x8e, 0x95,
    2, 0xad, 0x85, 2, 0x85, 0x86, 0xad, 0x84, 2, 0x85, 0x87, 0x4c, 0x41, 0xf0,
];

// sync.s, ending in a loop with VSYNC held high.
const SYNC_CODE: &[u8] = &[
    0xa9, 0, 0x85, 2, 0xa9, 2, 0x85, 0, 0x85, 1, 0xe6, 2, 0x85, 2, 0xa9, 0, 0x85, 0, 0x85, 1, 0x85,
    3, 0xa9, 2, 0x85, 0, 0x4c, 0x1a, 0xf0,
];

#[derive(Default, Debug, PartialEq, Eq)]
struct Trace {
    cycles: Vec<Event>,
    probes: Vec<(ProbeEvent, bool)>,
    grants: Vec<Reservation>,
    watch: Option<u64>,
}

impl Observer for Trace {
    type Reason = Vec<RuleMatch<&'static str>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        self.cycles.push(*event);
    }

    fn apply(&mut self, _: u16, _: &crate::Apply) {}

    fn reserve(&mut self, _: u16, reservation: &Reservation) {
        self.grants.push(*reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.probes.push((*event, resumed));
        match event {
            ProbeEvent::After { at, .. } | ProbeEvent::Before { at, .. }
                if Some(*at) == self.watch && !resumed =>
            {
                Flow::Stop(vec![RuleMatch {
                    rule_id: 1,
                    reason: "bus",
                }])
            }
            _ => Flow::Continue,
        }
    }
}

impl Rewind for Trace {
    type Mark = [usize; 3];
    fn mark(&mut self) -> Self::Mark {
        [self.cycles.len(), self.probes.len(), self.grants.len()]
    }

    fn rewind(&mut self, &[cycles, probes, grants]: &Self::Mark) {
        self.cycles.truncate(cycles);
        self.probes.truncate(probes);
        self.grants.truncate(grants);
    }
}

pub(super) fn boot(config: Config, rom: &[u8]) -> System<A2600> {
    System::a2600_power_on(config, rom.into(), INSTANCE).unwrap()
}

pub(super) fn program(code: &[u8]) -> Vec<u8> {
    let mut image = vec![0xea; 4096];
    image[..code.len()].copy_from_slice(code);
    image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    image
}

fn run(machine: &mut System<A2600>, trace: &mut Inspect<Trace>, to: u64) {
    let target = Time::md(to);
    assert_eq!(
        machine.run_until(trace, target, &mut machine.slot()),
        RunOutcome::Reached(target)
    );
}

pub(super) fn play(machine: &mut System<A2600>, to: u64) {
    let target = Time::md(to);
    assert_eq!(
        machine.run_until(&mut Play, target, &mut machine.slot()),
        RunOutcome::Reached(target)
    );
}

fn frame(machine: &mut System<A2600>, to: u64) -> FrameRun<Infallible> {
    let mut workspace = FrameWorkspace {
        recovery: &mut machine.slot(),
        equality: &mut machine.slot(),
    };
    machine.run_frame_bounded(&mut Play, Time::md(to), &mut workspace)
}

/// Edit the machine behind its bus, at the current cut.
pub(super) fn tamper(system: &mut System<A2600>, op: impl FnOnce(&mut Machine)) {
    let cut = system.cut();
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    op(pass.machine_mut());
    pass.commit(cut);
}

pub(super) fn positional(machine: &System<A2600>) -> Vec<u8> {
    let mut out = vec![0; machine.a2600_positional_len()];
    machine
        .a2600_encode(&mut out, &mut machine.state_scratch())
        .unwrap();
    out
}

pub(super) fn file(machine: &System<A2600>) -> Vec<u8> {
    let mut tools = machine.a2600_file_tools().unwrap();
    let mut out = vec![0; tools.size_bound()];
    let len = machine.a2600_save_file(&mut out, &mut tools).unwrap();
    out.truncate(len);
    out
}

pub(super) fn check_splits(config: Config, rom: &[u8], edges: &[u64], until: u64) {
    let mut straight = boot(config, rom);
    let mut baseline = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut straight, &mut baseline, until);
    let expected = positional(&straight);
    for edge in edges.iter().flat_map(|&t| [t - 1, t, t + 1]) {
        let mut split = boot(config, rom);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut split, &mut trace, edge);
        let mut slot = split.slot();
        split.save(&mut slot).unwrap();
        let pos = positional(&split);
        let saved_file = file(&split);
        let mut from_pos = boot(config, rom);
        from_pos
            .a2600_decode(&pos, &mut from_pos.state_scratch())
            .unwrap();
        let mut from_file = boot(config, rom);
        from_file
            .a2600_load_file(&saved_file, &mut from_file.a2600_file_tools().unwrap())
            .unwrap();
        let mark = trace.obs.mark();
        run(&mut split, &mut trace, until);
        assert_eq!(trace.obs, baseline.obs, "split trace at {edge}");
        assert_eq!(positional(&split), expected, "split state at {edge}");
        split.load(&mut slot).unwrap();
        for machine in [&mut split, &mut from_pos, &mut from_file] {
            trace.obs.rewind(&mark);
            run(machine, &mut trace, until);
            assert_eq!(trace.obs, baseline.obs, "restored trace at {edge}");
            assert_eq!(positional(machine), expected, "restored state at {edge}");
        }
    }
}

#[test]
fn a2600_zero_wait_wsync_and_flat_bus_ties() {
    let mut code = vec![0xea; 33];
    code.extend_from_slice(&[0x85, 0x02, 0xe6, 0x02, 0xea, 0x02]);
    let rom = program(&code);
    let mut machine = boot(Config::default(), &rom);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut machine, &mut trace, 3 * LINE_TICKS + CPU_TICKS);
    let writes: Vec<_> = trace
        .obs
        .cycles
        .iter()
        .filter_map(|event| match event {
            Event::Cycle {
                addr: 2,
                kind: CycleKind::Write,
                effect,
                ..
            } => Some(*effect),
            _ => None,
        })
        .collect();
    assert_eq!(
        writes,
        [
            LINE_TICKS - 1,
            LINE_TICKS + 4 * CPU_TICKS - 1,
            LINE_TICKS + 5 * CPU_TICKS - 1
        ]
    );
    assert!(trace.obs.grants.iter().any(|g| g.grant.edge == LINE_TICKS));
    assert!(
        !trace
            .obs
            .grants
            .iter()
            .any(|g| (LINE_TICKS + 5 * CPU_TICKS..2 * LINE_TICKS).contains(&g.grant.edge))
    );
    for t in [LINE_TICKS, 2 * LINE_TICKS] {
        assert!(trace.obs.grants.iter().any(|g| g.grant.edge == t));
    }
    check_splits(
        Config::default(),
        &rom,
        &[
            LINE_TICKS - CPU_TICKS,
            LINE_TICKS - 1,
            LINE_TICKS,
            writes[1],
            writes[1] + 1,
            writes[2],
            writes[2] + 1,
            2 * LINE_TICKS - 1,
            2 * LINE_TICKS,
        ],
        2 * LINE_TICKS + 7 * CPU_TICKS,
    );
}

#[test]
fn a2600_armed_field_tie_leaves_fall_and_completion_pending() {
    let rom = program(SYNC_CODE);
    let mut straight = boot(Config::default(), &rom);
    let mut trace = Inspect::trace(
        Trace {
            watch: Some(FALL - 1),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    run(&mut straight, &mut trace, FALL);

    for t in [FALL - 2, FALL - 1] {
        let mut machine = boot(Config::default(), &rom);
        let mut watch = Inspect::trace(
            Trace {
                watch: Some(FALL - 1),
                ..Trace::default()
            },
            TableKind::Exact,
        );
        run(&mut machine, &mut watch, t);
        watch.stopping = true;
        let mut workspace = FrameWorkspace {
            recovery: &mut machine.slot(),
            equality: &mut machine.slot(),
        };
        let result = machine.run_frame_stoppable(
            &mut watch,
            Time::md(FALL + 1),
            &mut workspace,
            Some(RuleMatch {
                rule_id: 2,
                reason: "frame",
            }),
        );
        let RunOutcome::Stopped { cut, stops } = result.outcome else {
            panic!("{result:?}")
        };
        assert_eq!(cut, Time::md(FALL));
        assert_eq!(result.end, Some(FieldEnd::QualifiedFall));
        assert_eq!(
            stops.iter().map(|s| s.reason).collect::<Vec<_>>(),
            ["bus", "frame"]
        );
        assert_eq!(stops[1].site, StopSite::FieldEnd);
        assert!(stops.iter().all(|s| !s.pending));
        assert_eq!(trace.obs, watch.obs);
        assert_eq!(positional(&straight), positional(&machine));
        assert!(machine.a2600_timing().vsync());
        let next =
            machine.run_frame_stoppable(&mut watch, Time::md(FALL + 1), &mut workspace, None);
        assert_eq!(
            next,
            FrameRun {
                outcome: RunOutcome::Reached(Time::md(FALL + 1)),
                end: None
            }
        );
        assert!(!machine.a2600_timing().vsync());
    }
}

#[test]
fn a2600_armed_grant_stop_replays_the_exclusive_prefix() {
    let rom = program(&[0xa9, 0, 0x85, 2, 0xa5, 0x80, 0x02]);
    let mut machine = boot(Config::default(), &rom);
    let mut trace = Inspect::trace(
        Trace {
            watch: Some(LINE_TICKS),
            ..Trace::default()
        },
        TableKind::Fast,
    );
    let mut workspace = FrameWorkspace {
        recovery: &mut machine.slot(),
        equality: &mut machine.slot(),
    };
    trace.stopping = true;
    let result =
        machine.run_frame_stoppable(&mut trace, Time::md(LINE_TICKS + 1), &mut workspace, None);
    let RunOutcome::Stopped { cut, stops } = result.outcome else {
        panic!("{result:?}")
    };
    assert_eq!(cut, Time::md(LINE_TICKS));
    assert_eq!(result.end, None);
    assert_eq!(stops.len(), 1);
    assert!(stops[0].pending);
    assert_eq!(
        trace.obs.grants.last().unwrap().end.unwrap().edge,
        12 * CPU_TICKS
    );
    let mut straight = boot(Config::default(), &rom);
    play(&mut straight, LINE_TICKS);
    assert_eq!(positional(&straight), positional(&machine));

    trace.resume.replace(&stops);
    assert_eq!(
        machine
            .run_frame_stoppable(&mut trace, Time::md(LINE_TICKS + 1), &mut workspace, None)
            .outcome,
        RunOutcome::Reached(Time::md(LINE_TICKS + 1))
    );
    assert_eq!(trace.obs.grants.last().unwrap().grant.edge, LINE_TICKS);
}

#[test]
fn a2600_riot_ticks_through_ready_wait() {
    // At divide-by-one, cycle 13 loads 90 and cycle 80 reads INTIM.
    // The timer decrements 67 times, including the cycles held by WSYNC.
    let rom = program(&[
        0xa9, 90, 0x8d, 0x94, 2, 0x85, 2, 0xad, 0x84, 2, 0x85, 0x80, 0x02,
    ]);
    let mut machine = boot(Config::default(), &rom);
    play(&mut machine, 90 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 23);
}

#[test]
fn a2600_switch_timestamps_and_state_identity() {
    let rom = program(&[0x02]);
    let mut machine = boot(Config::default(), &rom);
    let edge = Time::md(CPU_TICKS - 1);
    machine
        .a2600_submit_switch(edge, ConsoleSwitch::Reset, true)
        .unwrap();
    machine
        .a2600_submit_switch(edge, ConsoleSwitch::Select, true)
        .unwrap();
    machine
        .a2600_submit_switch(edge, ConsoleSwitch::Reset, false)
        .unwrap();
    play(&mut machine, edge.edge);
    assert_eq!(machine.a2600_peek(0x282), 0xff);
    let state = file(&machine);
    play(&mut machine, edge.edge + 1);
    assert_eq!(machine.a2600_peek(0xfe2), 0xfd);
    assert_eq!(machine.machine().board.events[0].at, None);
    let mut other = boot(
        Config {
            seed: 7,
            ..Config::default()
        },
        &rom,
    );
    assert_ne!(
        other.machine().riot.ram.bytes(),
        machine.machine().riot.ram.bytes()
    );
    let before = positional(&other);
    assert!(
        other
            .a2600_load_file(&state, &mut other.a2600_file_tools().unwrap())
            .is_err()
    );
    assert_eq!(positional(&other), before);
    let mut secam = boot(
        Config {
            standard: VideoStandard::Secam,
            ..Config::default()
        },
        &rom,
    );
    secam
        .a2600_submit_switch(Time::md(0), ConsoleSwitch::Colour, true)
        .unwrap();
    play(&mut secam, 1);
    assert_eq!(secam.a2600_peek(0x282), 0xf7);
    assert_eq!(secam.a2600_config().ticks_per_second(), 160_312_500);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut secam, &mut trace, 312 * LINE_TICKS);
    assert_eq!(trace.counters.masters[0].cycles, 23_711);
    // One grant was already installed by the first tick in Play.
    assert_eq!(trace.obs.cycles.len(), 23_712);
}

#[test]
fn a2600_cartridge_address_and_data_snoop() {
    #[derive(Default)]
    struct Snooper {
        transfers: Vec<(Proposal, u8)>,
        seen: Option<Proposal>,
        reads: usize,
    }
    impl Cartridge for Snooper {
        fn address(&mut self, cycle: Proposal) {
            assert!(self.seen.replace(cycle).is_none());
        }
        fn read(&mut self, address: u16, residue: u8) -> u8 {
            assert_eq!(self.seen.unwrap().pin_address, address);
            self.reads += 1;
            self.peek(address, residue)
        }
        fn peek(&self, _: u16, residue: u8) -> u8 {
            residue ^ 0xff
        }
        fn data(&mut self, cycle: Proposal, data: u8) {
            assert_eq!(self.seen.take(), Some(cycle));
            self.transfers.push((cycle, data));
        }
    }
    let mut machine = boot(Config::default(), &program(&[0x02]));
    let before = positional(&machine);
    assert_eq!(machine.a2600_peek(0xf000), 0x02);
    assert_eq!(positional(&machine), before);
    let mut access = machine.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let m = pass.machine_mut();
    let mut cart = Snooper::default();
    for (id, (logical_address, direction, kind, expected)) in [
        (0x2180, Direction::Write(0xa6), AccessKind::DummyWrite, 0xa6),
        (0x0080, Direction::Read, AccessKind::DummyRead, 0xa6),
        (0xf123, Direction::Read, AccessKind::DummyRead, 0x59),
        (0xf123, Direction::Write(0x33), AccessKind::DataWrite, 0x33),
    ]
    .into_iter()
    .enumerate()
    {
        let proposal = Proposal {
            id: id as u64,
            logical_address,
            pin_address: logical_address & 0x1fff,
            direction,
            kind,
            logical_sync: false,
            pin_sync: None,
            hold_eligible: direction == Direction::Read,
        };
        assert_eq!(
            transfer(
                &mut cart,
                &mut m.riot,
                &mut m.board,
                InputBus {
                    tia: &m.tia,
                    ports: &mut m.ports,
                    config: m.parameters.config
                },
                proposal,
                0
            ),
            expected
        );
        assert_eq!(cart.transfers.last(), Some(&(proposal, expected)));
    }
    assert_eq!(cart.reads, 1);
    assert_eq!(cart.transfers.len(), 4);
}

fn check_timer_fixture(rom: &[u8]) {
    let mut machine = boot(Config::default(), rom);
    play(&mut machine, 100 * CPU_TICKS);
    assert_eq!(
        &machine.machine().riot.ram.bytes()[..8],
        [0, 0x80, 0xff, 0x80, 0xfe, 0, 0x80, 0x4a]
    );
}

#[test]
fn a2600_riot_timer_ties_restore_at_adjacent_ticks() {
    let timer = program(TIMER_CODE);
    check_timer_fixture(&timer);
    // INTIM one cycle before, on and after the wrap, plus the same-cycle reload.
    let timer_edges: Vec<_> = [17, 37, 57, 79, 90]
        .into_iter()
        .flat_map(|cycles| {
            [
                (cycles - 1) * CPU_TICKS,
                cycles * CPU_TICKS - 1,
                cycles * CPU_TICKS,
            ]
        })
        .collect();
    check_splits(Config::default(), &timer, &timer_edges, 100 * CPU_TICKS);
}

fn check_sync_fixture(rom: &[u8]) {
    let mut machine = boot(Config::default(), rom);
    assert_eq!(frame(&mut machine, FALL - 1).end, None);
    assert_eq!(frame(&mut machine, FALL).end, Some(FieldEnd::QualifiedFall));
    assert_eq!(machine.cut(), Time::md(FALL));
    assert_eq!(machine.a2600_timing().h(), 15);
    assert!(machine.a2600_timing().vsync());
    assert_eq!(frame(&mut machine, FALL).end, None);
    play(&mut machine, FALL + 1);
    assert!(!machine.a2600_timing().vsync());
    let second_forced = FIRST_FORCED + MAX_FIELD_TICKS;
    assert_eq!(frame(&mut machine, FIRST_FORCED - 1).end, None);
    for cut in [FIRST_FORCED, second_forced] {
        assert_eq!(
            frame(&mut machine, cut + 10),
            FrameRun {
                outcome: RunOutcome::Reached(Time::md(cut)),
                end: Some(FieldEnd::Forced675),
            }
        );
        assert!(machine.a2600_timing().vsync());
        assert_eq!(machine.a2600_timing().h(), 0);
        assert!(!machine.a2600_timing().boundary().unwrap().aligned);
    }
}

#[test]
fn a2600_sync_and_first_ceiling_restore_at_adjacent_ticks() {
    let sync = program(SYNC_CODE);
    check_sync_fixture(&sync);
    check_splits(
        Config::default(),
        &sync,
        &[
            LINE_TICKS - 1,
            LINE_TICKS,
            2 * LINE_TICKS,
            FALL - 1,
            FALL,
            RSYNC - 1,
            RSYNC,
            RSYNC + CPU_TICKS,
            LINE_TICKS + 8 * CPU_TICKS + COLOUR_TICKS,
        ],
        RSYNC + 20 * CPU_TICKS,
    );
    check_splits(
        Config::default(),
        &sync,
        &[FIRST_FORCED],
        FIRST_FORCED + CPU_TICKS,
    );
}

#[test]
#[ignore = "assemble the source fixtures first, then set TOP_A2600_TESTROMS"]
fn a2600_ca65_roms() {
    let root = std::path::PathBuf::from(std::env::var_os("TOP_A2600_TESTROMS").unwrap());
    let load = |name: &str| std::fs::read(root.join(name)).unwrap();
    let timer = load("timer.a26");
    assert_eq!(&timer[..TIMER_CODE.len()], TIMER_CODE);
    check_timer_fixture(&timer);

    let mirrors = load("mirrors.a26");
    let config = Config {
        scheme: Scheme::Rom2K,
        ..Config::default()
    };
    let mut machine = boot(config, &mirrors);
    play(&mut machine, 100 * CPU_TICKS);
    assert_eq!(
        &machine.machine().riot.ram.bytes()[1..8],
        [0x5a, 0x5a, 0xff, 0x5a, 0x2e, 0x8c, 0x36]
    );

    let sync = load("sync.a26");
    assert_eq!(&sync[..SYNC_CODE.len()], SYNC_CODE);
    check_sync_fixture(&sync);
    super::input_tests::check_controller_roms(&load);
}

fn check_tier2_boards(root: &std::path::Path) {
    // WD, CM, FA2, 4A50 and DPC walkers. FA2 also runs a flash write and read-back,
    // so it needs several fields.
    let boards: [(&str, Scheme, &[u8], u64); 5] = [
        ("wd.a26", Scheme::Wd, &[0, 1, 0x5a, 1, 2, 4, 0x5a, 7], 200),
        ("cm.a26", Scheme::Cm, &[3, 1, 2, 0, 0x5a, 0x5a], 200),
        ("fa2.a26", Scheme::Fa2, &[0, 3, 6, 1, 0x42, 0], 400_000),
        (
            "4a50.a26",
            Scheme::S4A50,
            &[0, 255, 24, 250, 239, 0x97, 0x31, 0, 0x97],
            2000,
        ),
        ("dpc.a26", Scheme::Dpc, &[0xff, 0xff, 0xff, 0, 3, 7, 4], 200),
    ];
    for (name, scheme, expected, cycles) in boards {
        let rom = std::fs::read(root.join(name)).unwrap();
        let config = Config {
            scheme,
            ..Config::default()
        };
        let mut machine = boot(config, &rom);
        play(&mut machine, cycles * CPU_TICKS);
        let ram = machine.machine().riot.ram.bytes();
        assert_eq!(&ram[..expected.len()], expected, "{name}");
        if cycles < 1000 {
            check_splits(
                config,
                &rom,
                &[40 * CPU_TICKS, 77 * CPU_TICKS],
                150 * CPU_TICKS,
            );
        }
    }
}

#[test]
#[ignore = "assemble the source fixtures first, then set TOP_A2600_TESTROMS"]
fn a2600_tier2_ca65_boot_fixtures() {
    let root = std::path::PathBuf::from(std::env::var_os("TOP_A2600_TESTROMS").unwrap());
    // Each walker stores the identity byte of every bank it visits from $80.
    // The cold 6507 fetches from a seeded PC during reset, so the schemes that
    // decode A12-low addresses (SB, X07, MDM) may already have switched when
    // the first byte is stored. Their boot bank is covered by the unit tests.
    let walkers: [(&str, Scheme, &[u8], usize); 8] = [
        ("ef.a26", Scheme::Ef, &[1, 7, 15, 0], 0),
        ("df.a26", Scheme::Df, &[15, 20, 31, 0], 0),
        ("bf.a26", Scheme::Bf, &[1, 33, 63, 0], 0),
        ("f0.a26", Scheme::F0, &[15, 0, 1, 2], 0),
        ("sb.a26", Scheme::Sb, &[31, 3, 17, 0], 1),
        ("x07.a26", Scheme::X07, &[0, 5, 14, 2], 1),
        ("mdm.a26", Scheme::Mdm, &[0, 2, 5, 7, 2, 2], 1),
        ("fc.a26", Scheme::Fc, &[0, 3, 6, 1], 0),
    ];
    for (name, scheme, expected, first) in walkers {
        let rom = std::fs::read(root.join(name)).unwrap();
        let config = Config {
            scheme,
            ..Config::default()
        };
        let mut machine = boot(config, &rom);
        play(&mut machine, 200 * CPU_TICKS);
        let ram = machine.machine().riot.ram.bytes();
        assert_eq!(&ram[first..expected.len()], &expected[first..], "{name}");
        check_splits(
            config,
            &rom,
            &[40 * CPU_TICKS, 77 * CPU_TICKS],
            150 * CPU_TICKS,
        );
    }
    check_tier2_boards(&root);
    for (name, scheme, expected) in [
        ("3e.a26", Scheme::ThreeE, &[3_u8, 1, 0x5a, 0x5a, 2][..]),
        ("3eplus.a26", Scheme::ThreeEPlus, &[5, 6, 0x5a, 0x5a][..]),
    ] {
        let rom = std::fs::read(root.join(name)).unwrap();
        let mut machine = boot(
            Config {
                scheme,
                ..Config::default()
            },
            &rom,
        );
        play(&mut machine, 200 * CPU_TICKS);
        assert_eq!(
            &machine.machine().riot.ram.bytes()[..expected.len()],
            expected,
            "{name}"
        );
    }
    for (name, scheme, games) in [
        ("4in1.a26", Scheme::FourInOne, 4_u8),
        ("8in1.a26", Scheme::EightInOne, 8),
    ] {
        let rom = std::fs::read(root.join(name)).unwrap();
        let mut machine = boot(
            Config {
                scheme,
                ..Config::default()
            },
            &rom,
        );
        let mut at = 0;
        for pass in 0..=games {
            at += 100 * CPU_TICKS;
            if pass > 0 {
                machine
                    .a2600_submit_input(Time::md(at - 99 * CPU_TICKS), Input::PowerOn)
                    .unwrap();
            }
            play(&mut machine, at);
            assert_eq!(machine.a2600_peek(0x80), pass % games, "{name} pass {pass}");
        }
    }
}

#[test]
#[ignore = "requires a SHA-1 verified uncompressed Atari cartridge in TOP_A2600_BOOT_ROM"]
fn a2600_catalogue_boot_milestone() {
    use sha1::{Digest, Sha1};
    let Some(path) = std::env::var_os("TOP_A2600_BOOT_ROM") else {
        return;
    };
    let rom = std::fs::read(path).expect("read the supplied cartridge");
    let hash = alloc::format!("{:x}", Sha1::digest(&rom));
    let (scheme, loop_pc) = match hash.as_str() {
        "21d983f2f52b84c22ecae84b0943678ae2c31c10" => (Scheme::Rom2K, 0xf143),
        "e07e48d463d30321239a8acc00c490f27f1f7422" => (Scheme::Rom4K, 0xf109),
        "d68937e57a367e61eaa4b44550ae8b9d69456661" => (Scheme::F8, 0xdb61),
        "4f87be0ef16a1d0389226d1fbda9b4c16b06e13e" => (Scheme::F8Sc, 0xd9a5),
        "68a7cb3ff847cd987a551f3dd9cda5f90ce0a3bf" => (Scheme::F6, 0xf655),
        "79e746524520da546249149c33614fc23a4f2a51" => (Scheme::F6Sc, 0x980f),
        "bbcac5c5b2384ab6aa83574e6b9486c4b60822d4" => (Scheme::F4, 0xf741),
        "59d004547e693aa05bb3333f055163ade2c9ea95" => (Scheme::F4Sc, 0x713b),
        "21a3ee57cb622f410ffd51986ab80acadb8d44b7" => (Scheme::Fe, 0xf27f),
        "4bd87ba8b3b6d7850e3ea41b4d494c3b12659f27" => (Scheme::E0, 0xfd72),
        "f3a61be1e29b42c0675db51c01f80852ad31d915" => (Scheme::E7, 0xfe00),
        "5db168bb450dc82f618dfa60b9f271ade3a057c7" => (Scheme::ThreeF, 0x357b),
        "fc1a0b58765a7dcbd8e33562e1074ddd9e0ac624" => (Scheme::Fa, 0xd4a9),
        "fba461d2a2d1395945806c883f4dca925712885e" => (Scheme::Ua, 0xf545),
        "4c66b84ab0d25e46729bbcf23f985d59ca8520ad" => (Scheme::Cv, 0xfb5e),
        "46977baf0e1ee6124b524258879c46f80d624fae" => (Scheme::F0, 0xf27c),
        "ce616d66d4ed90ddc972ea22555df73f6b41af8c" => (Scheme::Fc, 0xb035),
        "97ffc252438a5c9361096a1151bdbf79bd717cb3" => (Scheme::ThirtyTwoInOne, 0xf029),
        "b1d552d77add00d1e75af3f122cbcd9e547948fb" => (Scheme::WdSw, 0xd645),
        "920cfbd517764ad3fa6a7425c031bd72dc7d927c" => (Scheme::Dpc, 0xf95d),
        _ => panic!("no boot fixture for SHA-1 {hash}"),
    };
    let resolved = top_cart::a2600::resolve(&rom, None, None).unwrap();
    assert_eq!(resolved.source, top_cart::a2600::MapperSource::Catalogue);
    assert_eq!(resolved.scheme, scheme);
    let mut machine = boot(
        Config {
            scheme,
            ..Config::default()
        },
        &rom,
    );
    // A qualified VSYNC at the same PC on three consecutive fields
    // demonstrates that the CPU reaches the recurring display loop.
    let mut cut = 0;
    let mut consecutive = 0;
    // MegaBoy checksums all sixteen banks first, which takes about 25 fields.
    let fields = if scheme == Scheme::F0 { 60 } else { 12 };
    for _ in 0..fields {
        let result = frame(&mut machine, cut + MAX_FIELD_TICKS + LINE_TICKS);
        let RunOutcome::Reached(next) = result.outcome else {
            panic!("unexpected boot stop for SHA-1 {hash}");
        };
        cut = next.edge;
        if result.end == Some(FieldEnd::QualifiedFall) && machine.a2600_registers().pc == loop_pc {
            consecutive += 1;
            if consecutive == 3 {
                std::println!("{scheme} display loop ${loop_pc:04X} at tick {cut}");
                return;
            }
        } else {
            consecutive = 0;
        }
    }
    panic!("SHA-1 {hash} did not reach three consecutive fields at ${loop_pc:04X}");
}

#[test]
fn a2600_mapper_file_layout() {
    assert_eq!(
        top_state::file::layout::<cart::Latches>(),
        0xb05c_8778_38cb_4358
    );
}

#[test]
fn a2600_mapper_split_restore_keeps_fe_arm_and_ram_pages() {
    // LDA $01FE arms FE, then the CLD opcode is $D8 and selects bank 1.
    let mut fe = program(&[0xad, 0xfe, 0x01, 0xd8, 0x02]);
    fe.extend(program(&[
        0xad, 0xfe, 0x01, 0xd8, 0xa9, 0x51, 0x85, 0x80, 0x02,
    ]));
    let config = Config {
        scheme: Scheme::Fe,
        ..Config::default()
    };
    check_splits(
        config,
        &fe,
        &[11 * CPU_TICKS, 12 * CPU_TICKS],
        30 * CPU_TICKS,
    );
    let mut machine = boot(config, &fe);
    play(&mut machine, 30 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0x51);

    // LDA #$42; STA $F07F; INC $F07F; LDA $F0FF; STA $80; JAM.
    let mut sc = vec![0xea; 4096];
    sc[0x100..0x10e].copy_from_slice(&[
        0xa9, 0x42, 0x8d, 0x7f, 0xf0, 0xee, 0x7f, 0xf0, 0xad, 0xff, 0xf0, 0x85, 0x80, 0x02,
    ]);
    sc[0xffc..0xffe].copy_from_slice(&0xf100_u16.to_le_bytes());
    let config = Config {
        scheme: Scheme::Rom4KSc,
        ..Config::default()
    };
    check_splits(
        config,
        &sc,
        &[13 * CPU_TICKS, 17 * CPU_TICKS, 19 * CPU_TICKS],
        30 * CPU_TICKS,
    );
    let mut machine = boot(config, &sc);
    play(&mut machine, 30 * CPU_TICKS);
    assert_eq!(machine.a2600_cartridge().ram()[127], 0xf1);
    assert_eq!(machine.a2600_peek(0x80), 0xf1);
}

#[test]
fn a2600_synthetic_low_address_mapper_boot() {
    use cart::Bank;
    for (scheme, address) in [(Scheme::S0840, 0x0840_u16), (Scheme::UaSw, 0x0220)] {
        let [lo, hi] = address.to_le_bytes();
        let mut rom = program(&[0xad, lo, hi, 0x02]);
        rom.extend(program(&[
            0xad, lo, hi, 0xa9, 0x65, 0x85, 0x80, 0x4c, 7, 0xf0,
        ]));
        let mut machine = boot(
            Config {
                scheme,
                ..Config::default()
            },
            &rom,
        );
        machine.a2600_log_hotspots(true);
        play(&mut machine, 30 * CPU_TICKS);
        assert_eq!(machine.a2600_peek(0x80), 0x65, "{scheme}");
        let hit = machine
            .a2600_cartridge()
            .hotspots()
            .unwrap()
            .back()
            .unwrap();
        assert_eq!(hit.cycle.pin_address, address);
        assert_eq!(hit.window.bank, Bank::Rom(1));
    }
}

#[test]
fn a2600_tier2_synthetic_boots_and_split_restores() {
    // FC: stage bank 1 over two writes, then the commit read fetches the next
    // opcode from bank 1 at the same address.
    let stage = [
        0xa9, 0x01, 0x8d, 0xf8, 0xff, 0xa9, 0x00, 0x8d, 0xf9, 0xff, 0xad, 0xfc, 0xff,
    ];
    let mut fc = program(&stage);
    fc.extend(program(&[]));
    fc[4096 + stage.len()..][..7].copy_from_slice(&[0xa9, 0x77, 0x85, 0x80, 0x4c, 0x11, 0xf0]);
    let config = Config {
        scheme: Scheme::Fc,
        ..Config::default()
    };
    check_splits(
        config,
        &fc,
        &[9 * CPU_TICKS, 14 * CPU_TICKS, 18 * CPU_TICKS],
        40 * CPU_TICKS,
    );
    let mut machine = boot(config, &fc);
    play(&mut machine, 40 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0x77);

    // 3E: select ROM bank 2, read it, then switch the low window to RAM bank 5
    // and read back a write. The code runs from the fixed upper half.
    let mut e3 = vec![0xea; 4 * 2048];
    e3[2 * 2048] = 0x66;
    let code = [
        0xa9, 0x02, 0x85, 0x3f, 0xad, 0x00, 0xf0, 0x85, 0x80, 0xa9, 0x05, 0x85, 0x3e, 0xa9, 0x5a,
        0x8d, 0x00, 0xf4, 0xad, 0x00, 0xf0, 0x85, 0x81, 0x4c, 0x17, 0xf8,
    ];
    e3[3 * 2048..][..code.len()].copy_from_slice(&code);
    e3[4 * 2048 - 4..][..2].copy_from_slice(&0xf800_u16.to_le_bytes());
    let config = Config {
        scheme: Scheme::ThreeE,
        ..Config::default()
    };
    check_splits(
        config,
        &e3,
        &[10 * CPU_TICKS, 20 * CPU_TICKS, 28 * CPU_TICKS],
        60 * CPU_TICKS,
    );
    let mut machine = boot(config, &e3);
    play(&mut machine, 60 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0x66);
    assert_eq!(machine.a2600_peek(0x81), 0x5a);
    assert_eq!(machine.a2600_cartridge().ram()[5 * 1024], 0x5a);
}

#[test]
fn a2600_program_starts_with_the_stack_at_fd() {
    // TSX, STX $80, then jam.
    let rom = program(&[0xba, 0x86, 0x80, 0x02]);
    for seed in [0, 1, 0x5eed] {
        let config = Config {
            seed,
            ..Config::default()
        };
        let mut machine = boot(config, &rom);
        play(&mut machine, 20 * CPU_TICKS);
        assert_eq!(machine.a2600_peek(0x80), 0xfd, "seed {seed}");
    }
}

#[test]
fn a2600_reset_does_not_move_an_fe_cartridge_to_bank_one() {
    // LDA #$5A, STA $80, then jam, behind a vector whose low half is $00. The last stack
    // cycle of the reset is $01FE. Bank 1 has no program and no vector.
    let mut rom = vec![0x02; 8192];
    rom[..5].copy_from_slice(&[0xa9, 0x5a, 0x85, 0x80, 0x02]);
    rom[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    let config = Config {
        scheme: Scheme::Fe,
        ..Config::default()
    };
    let mut machine = boot(config, &rom);
    play(&mut machine, 20 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0x5a);
}

#[test]
fn a2600_fe_call_and_return_change_the_bank() {
    // LDX #$FF, TXS, JSR $D010, STA $80, then jam. Bank 1: LDA #$5A, RTS.
    let mut rom = program(&[0xa2, 0xff, 0x9a, 0x20, 0x10, 0xd0, 0x85, 0x80, 0x02]);
    let mut high = vec![0x02; 4096];
    high[0x10..0x13].copy_from_slice(&[0xa9, 0x5a, 0x60]);
    rom.extend(high);
    let config = Config {
        scheme: Scheme::Fe,
        ..Config::default()
    };
    let mut machine = boot(config, &rom);
    play(&mut machine, 60 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0x5a);
}

#[test]
fn a2600_multicart_slice_advances_on_each_power_cycle() {
    // Each 2 KiB slice stores its own tag and loops.
    let mut rom = vec![0xea; 4 * 2048];
    for game in 0..4_usize {
        let at = game * 2048;
        rom[at..][..7].copy_from_slice(&[
            0xa9,
            0xa0 + u8::try_from(game).unwrap(),
            0x85,
            0x80,
            0x4c,
            0x04,
            0xf8,
        ]);
        rom[at + 0x7fc..][..2].copy_from_slice(&0xf800_u16.to_le_bytes());
    }
    let config = Config {
        scheme: Scheme::FourInOne,
        game: 2,
        ..Config::default()
    };
    let mut machine = boot(config, &rom);
    play(&mut machine, 20 * CPU_TICKS);
    assert_eq!(machine.a2600_peek(0x80), 0xa2);
    let mut at = 20 * CPU_TICKS;
    for expected in [0xa3, 0xa0, 0xa1, 0xa2] {
        at += 20 * CPU_TICKS;
        machine
            .a2600_submit_input(Time::md(at - 19 * CPU_TICKS), Input::PowerOn)
            .unwrap();
        play(&mut machine, at);
        assert_eq!(machine.a2600_peek(0x80), expected);
    }
    // The advanced slice is part of the saved state and the file identity
    // carries the configured starting slice.
    let saved = file(&machine);
    let mut other = boot(config, &rom);
    play(&mut other, 20 * CPU_TICKS);
    assert_ne!(file(&other), saved);
    let other = Config { game: 1, ..config };
    assert_ne!(file(&boot(other, &rom)), file(&boot(config, &rom)));
    assert!(
        Mapper::with_game(
            Scheme::FourInOne,
            rom.into(),
            CART_PATH,
            PowerOn::default(),
            false,
            4
        )
        .is_err()
    );
}

/// A DPC image that programs music fetcher 5 and then copies the music level
/// to AUDV0 and RIOT RAM $80, and two random numbers to $81 and $82. The code
/// sits in bank 1 at $F100, above the chip's registers.
fn dpc_music_image() -> Vec<u8> {
    let code: &[u8] = &[
        0xa9, 0x00, 0x85, 0x15, // AUDC0 = 0: the volume is the output
        0xa9, 0x03, 0x8d, 0x45, 0xf0, // top = 3
        0xa9, 0x01, 0x8d, 0x4d, 0xf0, // bottom = 1
        0xa9, 0x10, 0x8d, 0x5d, 0xf0, // music mode on
        0xa9, 0x00, 0x8d, 0x55, 0xf0, // counter low: the top value
        0xad, 0x04, 0xf0, 0x85, 0x19, 0x85, 0x80, // level to AUDV0 and $80
        0xad, 0x00, 0xf0, 0x85, 0x81, // random to $81
        0xad, 0x00, 0xf0, 0x85, 0x82, // random to $82
        0x4c, 0x18, 0xf1, // loop
    ];
    let mut image = vec![0xea; 10_240];
    image[4096 + 0x100..][..code.len()].copy_from_slice(code);
    image[4096 + 0xffc..][..2].copy_from_slice(&0xf100_u16.to_le_bytes());
    image
}

#[test]
fn a2600_dpc_music_level_reaches_the_tia_volume_register() {
    let rom = dpc_music_image();
    let config = Config {
        scheme: Scheme::Dpc,
        ..Config::default()
    };
    let mut machine = boot(config, &rom);
    let mut levels = std::collections::BTreeSet::new();
    let (mut paired, mut volume) = (0, 0);
    let step = |r: u8| {
        let tap = |bit: u8| (r >> bit) & 1;
        (r << 1) | (1 ^ (tap(7) ^ tap(5) ^ tap(4) ^ tap(3)))
    };
    for k in 1..=200_u64 {
        play(&mut machine, (400 + 37 * k) * CPU_TICKS);
        let level = machine.a2600_peek(0x80);
        // One oscillator clock is about 60 CPU cycles; fetcher 5 is gated for
        // two of its four counts.
        assert!(matches!(level, 0 | 4), "level {level}");
        let amplitude = machine.a2600_audio().amplitudes[0];
        assert!(matches!(amplitude, 0 | 4), "amplitude {amplitude}");
        volume += usize::from(amplitude == level);
        levels.insert(level);
        // A cut inside the loop can fall between the two reads.
        paired += usize::from(machine.a2600_peek(0x82) == step(machine.a2600_peek(0x81)));
    }
    assert!(volume > 100, "{volume} of 200 cuts saw the level in AUDV0");
    assert!(paired > 100, "{paired} of 200 cuts saw consecutive numbers");
    assert_eq!(levels.into_iter().collect::<Vec<_>>(), [0, 4]);
    assert!(machine.a2600_cartridge().dpc_music_level().is_some());
    // Split runs, restores and the file layout see the oscillator state.
    check_splits(
        config,
        &rom,
        &[100 * CPU_TICKS, 333 * CPU_TICKS],
        700 * CPU_TICKS,
    );
}

mod audio;
mod ownership;
mod video;

#[test]
fn a2600_poke_ram_writes_riot_ram_at_a_canonical_cut() {
    let mut machine = boot(Config::default(), &program(&[0xea]));
    assert!(machine.a2600_poke_ram(0x90, 0x5a));
    assert_eq!(machine.a2600_peek(0x90), 0x5a);
    // The same value again changes nothing; the mirror at $0190 is the same cell.
    assert!(!machine.a2600_poke_ram(0x90, 0x5a));
    assert_eq!(machine.a2600_peek(0x190), 0x5a);
    // Outside $80..=$FF is refused.
    assert!(!machine.a2600_poke_ram(0x7f, 1));
    assert!(!machine.a2600_poke_ram(0x100, 1));
    let before = positional(&machine);
    assert!(machine.a2600_poke_ram(0x91, 1));
    assert_ne!(positional(&machine), before);
}

#[test]
#[ignore = "requires the SHA-1 verified Pitfall II cartridge in TOP_A2600_BOOT_ROM"]
fn a2600_dpc_pitfall2_plays_music_in_gameplay() {
    use sha1::{Digest, Sha1};
    let Some(path) = std::env::var_os("TOP_A2600_BOOT_ROM") else {
        return;
    };
    let rom = std::fs::read(path).expect("read the supplied cartridge");
    if alloc::format!("{:x}", Sha1::digest(&rom)) != "920cfbd517764ad3fa6a7425c031bd72dc7d927c" {
        return;
    }
    let config = Config {
        scheme: Scheme::Dpc,
        ..Config::default()
    };
    let mut machine = boot(config, &rom);
    let mut cut = 0;
    let (mut quiet, mut levels, mut amplitudes) = (true, std::collections::BTreeSet::new(), 0);
    let mut seen = std::collections::BTreeSet::new();
    for field in 0..300_u32 {
        // The game waits for Game Reset, then for the joystick button.
        if matches!(field, 20 | 26) {
            let input = Input::Switches {
                reset: field == 20,
                select: false,
                colour: true,
                difficulty_a: [true, true],
            };
            machine
                .a2600_submit_input(Time::md(cut + 10), input)
                .unwrap();
        }
        if matches!(field, 40 | 44) {
            let input = Input::Joypad {
                port: 0,
                directions: 0,
                fire: field == 40,
                extra: [false; 2],
            };
            machine
                .a2600_submit_input(Time::md(cut + 10), input)
                .unwrap();
        }
        let result = frame(&mut machine, cut + MAX_FIELD_TICKS + LINE_TICKS);
        let RunOutcome::Reached(next) = result.outcome else {
            panic!("unexpected stop in field {field}");
        };
        cut = next.edge;
        let level = machine.a2600_cartridge().dpc_music_level().unwrap();
        if field < 40 {
            quiet &= level == 0;
        } else if field > 45 {
            levels.insert(level);
            seen.insert(machine.a2600_audio().amplitudes[0]);
            amplitudes += usize::from(machine.a2600_audio().amplitudes[0] != 0);
        }
    }
    assert!(quiet, "music before the game starts");
    // Three voices sum their weights of 4, 5 and 6 as the tune plays.
    assert!(levels.len() >= 5, "levels {levels:?}");
    assert!(levels.iter().all(|&level| level <= 15));
    assert!(amplitudes > 50, "{amplitudes} fields with TIA volume");
    assert!(seen.len() >= 3, "TIA volumes {seen:?}");
}
