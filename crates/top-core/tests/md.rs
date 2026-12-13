// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU32;

use top_core::{
    Apply, Board, Event, Flow, Inspect, Observer, Play, ProbeEvent, Refresh, Reservation, Resource,
    RunOutcome, TableKind, Time,
};

#[path = "support/bounded.rs"]
mod bounded;
mod support;

use support::{emit, header, machine, sound_boot, write};

#[derive(Default, Clone)]
struct Trace {
    masters: [Vec<Event>; 3],
    resources: [Vec<Apply>; 6],
    reservations: [Vec<Reservation>; 2],
}

impl top_core::Rewind for Trace {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.masters[usize::from(master)].push(*event);
    }
    fn apply(&mut self, resource: u16, event: &Apply) {
        self.resources[usize::from(resource)].push(*event);
    }
    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.reservations[usize::from(resource)].push(*reservation);
    }
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[test]
fn dma_throughput_matches_destination_slot_cost_during_blanking() {
    // MD VDP spec (Kabuto, hw-measured): CRAM and VSRAM take one port slot
    // per word. In H32 forced blank, a slot is 20 master clocks (60 MD ticks).
    const WORDS: u16 = 32;
    const SLOT_TICKS: u64 = 60;
    const CONTROL: u32 = 0xc0_0004;
    const SOURCE: u32 = 0xff_0000;
    let last_address = 2 * (WORDS - 1);
    let ideal = u64::from(WORDS) * SLOT_TICKS;
    let fast = ideal..=ideal * 3 / 2;
    // 64 KiB VRAM drains two byte slots per word. A few words can
    // still be in the FIFO at release, so allow a shorter bus hold.
    let slow = ideal * 7 / 4..=ideal * 5 / 2;
    for (destination, dma, read, mask, duration) in [
        ("CRAM", [0xc000, 0x0080], 0x0020, 0x0eee, fast.clone()),
        ("VSRAM", [0x4000, 0x0090], 0x0010, 0x07ff, fast),
        ("64 KiB VRAM", [0x4000, 0x0080], 0, 0xffff, slow),
    ] {
        let mut rom = header();
        let last = 0x064e;
        write(&mut rom, SOURCE + u32::from(last_address), last, true);
        for word in [
            0x8114,
            0x8f02,
            0x9300 | WORDS,
            0x9400,
            0x9500,
            0x9680,
            0x977f,
        ] {
            write(&mut rom, CONTROL, word, true);
        }
        for word in dma {
            write(&mut rom, CONTROL, word, true);
        }
        write(&mut rom, CONTROL, last_address, true);
        write(&mut rom, CONTROL, read, true);
        // MOVE.W $C00000,D0 / STOP #$2700
        emit(&mut rom, &[0x3039, 0x00c0, 0x0000, 0x4e72, 0x2700]);

        let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
        let mut play = machine(Board::EARLY_NTSC, &rom, 2);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let cut = Time::md(12_000);
        assert_eq!(
            exact.run_until(&mut trace, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        for md in [&exact, &play] {
            assert_eq!(
                md.main_registers().d[0] & mask,
                u32::from(last),
                "{destination}"
            );
        }
        let (mut scratch, mut cache) = exact.hash_tools();
        assert_eq!(
            exact.state_hash(&mut scratch, &mut cache).unwrap(),
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            "{destination}"
        );

        let control_write = |word| {
            trace.obs.masters[0]
                .iter()
                .find_map(|event| match *event {
                    Event::Cycle {
                        addr: CONTROL,
                        kind: top_bus::CycleKind::Write,
                        data,
                        grant,
                        effect,
                        ..
                    } if data == u32::from(word) => Some((grant, effect)),
                    _ => None,
                })
                .unwrap()
        };
        let (_, start) = control_write(dma[1]);
        // Main can grant this readback command only after the last DMA
        // word is accepted. Leave room for setup, refresh and that grant.
        let (released, _) = control_write(last_address);
        let elapsed = released - start;
        assert!(
            duration.contains(&elapsed),
            "{destination}: {elapsed} ticks"
        );
        assert_eq!(
            trace.obs.masters[2]
                .iter()
                .filter(|event| matches!(event, Event::Cycle { .. }))
                .count(),
            usize::from(WORDS),
            "{destination}"
        );
    }
}

#[test]
fn six_button_reacquires_during_continuous_polling() {
    use top_io::{Accessory, Attachment, Event, PortId};

    let mut rom = header();
    write(&mut rom, 0xa1_0009, 0x40, false); // Port 1 drives TH.
    emit(&mut rom, &[0x7000]); // MOVEQ #0,D0 (number of ID replies)
    write(&mut rom, 0xa1_0003, 0x40, false); // poll: TH high
    write(&mut rom, 0xa1_0003, 0, false); // TH low
    // MOVE.B $A10003,D1 / ANDI.B #$F,D1 / BNE.S poll
    // ADDQ.W #1,D0 / BRA.S poll
    emit(
        &mut rom,
        &[
            0x1239, 0x00a1, 0x0003, 0x0201, 0x000f, 0x66e4, 0x5240, 0x60e0,
        ],
    );
    let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut inspect = Inspect::trace(top_core::Silent, TableKind::Exact);
    for md in [&mut exact, &mut play] {
        md.submit_input(
            Time::md(0),
            PortId::One,
            Event::Attach(Attachment::single(Accessory::Pad6, 0)),
        )
        .unwrap();
    }
    // PADPC (hw-measured, coarse): the roughly 290,000-tick NTSC
    // deadline expires during polling, then the ID phase can recur.
    for (at, replies) in [(180_000, 1), (450_000, 2)] {
        let cut = Time::md(at);
        assert_eq!(
            exact.run_until(&mut inspect, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(exact.main_registers().d[0], replies, "Exact at {at}");
        assert_eq!(play.main_registers().d[0], replies, "Play at {at}");
    }
}

fn rom() -> Vec<u8> {
    let mut rom = header();
    // Address mirrors, word and both byte strobes, and read the version pair.
    write(&mut rom, 0x00e0_1234, 0x9876, true);
    write(&mut rom, 0x00ff_1235, 0x22, false);
    emit(&mut rom, &[0x3239, 0x00fd, 0x1234, 0x3439, 0x00a1, 0x0000]);
    // Bank 0 read followed by bank $1C0 (work RAM at $E00000).
    let mut sound = vec![0x3a, 0x00, 0x80, 0x32, 0x00, 0x10];
    for bit in [0, 0, 0, 0, 0, 0, 1, 1, 1] {
        sound.extend([0x3e, bit, 0x32, 0x00, 0x60]);
    }
    sound.extend([
        0x3e, 0x57, 0x32, 0x35, 0x92, 0x3a, 0x35, 0x92, 0x32, 0x01, 0x10, 0x76,
    ]);
    sound_boot(&mut rom, &sound);
    // While the Z80 uses the main bus, keep fetching in a tight loop.
    emit(&mut rom, &[0x60fe, 0x4e71]);
    rom
}

#[test]
fn buses_and_cut_lockstep() {
    let rom = rom();
    let target = Time::md(85_000);
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let mut exact = machine(board, &rom, 1);
        let mut fast = machine(board, &rom, 2);
        let mut split = machine(board, &rom, 3);
        let mut restore = machine(board, &rom, 4);
        let mut exact_split = machine(board, &rom, 5);
        let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
        e.steps = NonZeroU32::MIN;
        let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
        assert_eq!(
            exact.run_until(&mut e, target, &mut exact.slot()),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            fast.run_until(&mut f, target, &mut fast.slot()),
            RunOutcome::Reached(target)
        );
        assert_eq!(e.obs.masters, f.obs.masters);
        assert_eq!(e.obs.resources, f.obs.resources);
        assert_eq!(e.obs.reservations, f.obs.reservations);
        verify_bridge(&f.obs);
        assert_eq!(&fast.work_ram()[0x1234..=0x1235], &[0x98, 0x57]);
        assert_eq!(&fast.sound_ram()[0x1000..=0x1001], &[0x00, 0xff]);
        assert_eq!(fast.main_registers().d[1] & 0xffff, 0x9822);
        assert_eq!(fast.main_registers().d[2] & 0xffff, 0xa0a0);
        let mut slot = split.slot();
        let (mut scratch, mut cache) = split.hash_tools();
        let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(fast.state_hash(&mut scratch, &mut cache).unwrap(), expected);
        let mut at = 0;
        let mut exact_exec = Inspect::trace(top_core::Silent, TableKind::Exact);
        let mut seed = 27_u32;
        while at < target.edge {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            at = (at + u64::from(seed % 311 + 1)).min(target.edge);
            let cut = Time::md(at);
            assert_eq!(
                split.run_until(&mut Play, cut, &mut split.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                restore.run_until(&mut Play, cut, &mut restore.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                split.state_hash(&mut scratch, &mut cache).unwrap(),
                restore.state_hash(&mut scratch, &mut cache).unwrap(),
                "cut at {at}",
            );
            assert_eq!(
                exact_split.run_until(&mut exact_exec, cut, &mut exact_split.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact_split.state_hash(&mut scratch, &mut cache).unwrap(),
                split.state_hash(&mut scratch, &mut cache).unwrap(),
                "exact and fast state at cut {at}",
            );
            split.save(&mut slot).unwrap();
            restore.load(&mut slot).unwrap();
        }
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
    }
}

fn verify_bridge(trace: &Trace) {
    let requests = &trace.reservations[Resource::Main as usize];
    let fetches_in_refresh = trace.masters[0]
        .iter()
        .filter(|event| {
            matches!(event, Event::Cycle { kind: top_bus::CycleKind::Fetch, grant, end, .. }
            if end - grant == 6 * 21)
        })
        .count();
    assert!(fetches_in_refresh > 0);
    let mut shared = 0;
    for main in requests.iter().filter(|entry| entry.master == 1) {
        let sound = trace.reservations[Resource::Sound as usize]
            .iter()
            .find(|entry| entry.master == 1 && entry.seq == main.seq)
            .unwrap();
        assert_eq!(sound.grant, main.grant);
        // The handoff's clock-grid gap already consumes part of the 8-C
        // exclusion; the physical strobe covers its remaining interval.
        assert!((1..=8 * 21).contains(&(main.end.unwrap().edge - main.grant.edge)));
        let request = trace.masters[1]
            .iter()
            .find_map(|e| match e {
                Event::Cycle { seq, request, .. } if *seq == main.seq => Some(*request),
                _ => None,
            })
            .unwrap();
        assert_eq!(sound.end.unwrap().edge - request, 6 * 45);
        shared += 1;
    }
    assert_eq!(shared, 3);
    assert!(trace.masters[1].iter().any(|event| {
        matches!(event, Event::Cycle { addr: 0x8000, grant, request, .. } if grant > request)
    }));
}

#[test]
fn missing_dtack_released_by_captured_reset() {
    let mut rom = header();
    emit(&mut rom, &[0x3039, 0x0080, 0x0000, 0x4e71]);
    let mut system = machine(Board::EARLY_NTSC, &rom, 1);
    assert_eq!(
        system.run_until(&mut Play, Time::md(2000), &mut system.slot()),
        RunOutcome::Reached(Time::md(2000))
    );
    system.submit_reset(Time::md(2010), true).unwrap();
    system.submit_reset(Time::md(2307), false).unwrap();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    system.run_until(&mut trace, Time::md(3500), &mut system.slot());
    assert!(trace.obs.masters[0].iter().any(|e| matches!(
        e,
        Event::Input {
            kind: top_bus::InputKind::Reset,
            at: 2016,
        }
    )));
    assert!(
        trace.obs.masters[0]
            .iter()
            .any(|e| matches!(e, Event::Cycle {
        addr: 0, grant, ..
    } if *grant >= 2307))
    );
}

#[test]
fn reset_release_matches_one_step_exact_at_every_cut() {
    let mut rom = header();
    // MOVE.W $A10008,D0 / NOP / BRA.S back to the MOVE
    emit(&mut rom, &[0x3039, 0x00a1, 0x0008, 0x4e71, 0x60f6]);
    let mut exact_mode = Inspect::trace(top_core::Silent, TableKind::Exact);
    exact_mode.steps = NonZeroU32::MIN;
    for assertion in 2000..=2062 {
        let mut play = machine(Board::EARLY_NTSC, &rom, 1);
        let mut exact = machine(Board::EARLY_NTSC, &rom, 2);
        for md in [&mut play, &mut exact] {
            md.submit_reset(Time::md(assertion), true).unwrap();
            md.submit_reset(Time::md(assertion + 64), false).unwrap();
        }
        let (mut play_scratch, mut play_cache) = play.hash_tools();
        let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
        let (mut play_slot, mut exact_slot) = (play.slot(), exact.slot());
        for tick in 2000..=2200 {
            let cut = Time::md(tick);
            assert_eq!(
                play.run_until(&mut Play, cut, &mut play_slot),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut exact_mode, cut, &mut exact_slot),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
                exact
                    .state_hash(&mut exact_scratch, &mut exact_cache)
                    .unwrap(),
                "reset assertion {assertion}, cut {tick}"
            );
        }
    }
}

#[test]
fn tmss_decode_and_independent_ram_refresh() {
    let board = Board {
        tmss: true,
        version: 1,
        work_refresh: Some(Refresh {
            period: 21,
            phase: 3,
            wait: 3,
        }),
        ..Board::EARLY_NTSC
    };
    let mut rom = header();
    write(&mut rom, 0x00a1_4000, 0x5345, true);
    write(&mut rom, 0x00a1_4002, 0x4741, true);
    write(&mut rom, 0x00c8_1004, 0x8000, true); // valid VDP mirror after unlock
    write(&mut rom, 0x00e0_0100, 0x5678, true);
    emit(&mut rom, &[0x3239, 0x00a1, 0x0000, 0x4e72, 0x2700, 0x4e71]);
    let mut md = machine(board, &rom, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    md.run_until(&mut trace, Time::md(8000), &mut md.slot());
    assert_eq!(&md.work_ram()[0x100..0x102], &[0x56, 0x78]);
    assert_eq!(md.main_registers().d[1] & 0xffff, 0xa1a1);
    assert!(trace.obs.masters[0].iter().any(|event| {
        matches!(event, Event::Cycle { addr: 0x00e0_0100, grant, end, .. } if end - grant == 7 * 21)
    }));
    assert!(trace.obs.masters[0].iter().any(|event| {
        matches!(event, Event::Cycle { addr: 0x00c8_1004, grant, end, .. } if end - grant == 4 * 21)
    }));
}

#[test]
fn reset_between_sound_sample_and_effect_preserves_the_granted_write() {
    let mut rom = header();
    // LD A,$77 / LD ($1F00),A / HALT
    sound_boot(&mut rom, &[0x3e, 0x77, 0x32, 0x00, 0x1f, 0x76]);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let end = Time::md(20_000);
    let mut reference = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.run_until(&mut trace, end, &mut reference.slot());
    let effect = trace.obs.masters[1]
        .iter()
        .find_map(|event| match event {
            Event::Cycle {
                addr: 0x1f00,
                kind: top_bus::CycleKind::Write,
                effect,
                ..
            } => Some(*effect),
            _ => None,
        })
        .unwrap();
    let assertion = effect - 46;
    let release = effect + 88;
    let mut split = machine(Board::EARLY_NTSC, &rom, 2);
    let mut restored = machine(Board::EARLY_NTSC, &rom, 3);
    for md in [&mut split, &mut restored] {
        md.submit_reset(Time::md(assertion), true).unwrap();
        md.submit_reset(Time::md(release), false).unwrap();
    }
    let mut slot = split.slot();
    let (mut scratch, mut cache) = split.hash_tools();
    split.run_until(&mut Play, Time::md(assertion), &mut split.slot());
    restored.run_until(&mut Play, Time::md(assertion), &mut restored.slot());
    for tick in assertion + 1..release + 50 {
        let cut = Time::md(tick);
        split.run_until(&mut Play, cut, &mut split.slot());
        restored.run_until(&mut Play, cut, &mut restored.slot());
        assert_eq!(
            split.sound_ram()[0x1f00],
            if tick <= effect { 0 } else { 0x77 }
        );
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            "reset cut {tick}"
        );
        split.save(&mut slot).unwrap();
        restored.load(&mut slot).unwrap();
    }
    let one = {
        let mut md = machine(Board::EARLY_NTSC, &rom, 5);
        md.submit_reset(Time::md(assertion), true).unwrap();
        md.submit_reset(Time::md(release), false).unwrap();
        md.run_until(&mut Play, end, &mut md.slot());
        md.state_hash(&mut scratch, &mut cache).unwrap()
    };
    split.run_until(&mut Play, end, &mut split.slot());
    assert_eq!(split.state_hash(&mut scratch, &mut cache).unwrap(), one);
}

#[test]
fn inspect_returns_an_exclusive_breakpoint_cut_and_resumes() {
    struct Breakpoint;
    impl top_core::Rewind for Breakpoint {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }
    impl Observer for Breakpoint {
        type Reason = Vec<top_core::RuleMatch<()>>;
        const ENABLED: bool = true;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            if !resumed
                && matches!(
                    event,
                    ProbeEvent::Before {
                        master: 0,
                        addr: 0x00e0_1234,
                        kind: top_bus::CycleKind::Write,
                        ..
                    }
                )
            {
                Flow::Stop(vec![top_core::RuleMatch {
                    rule_id: 1,
                    reason: (),
                }])
            } else {
                Flow::Continue
            }
        }
    }
    let cart = rom();
    let mut md = machine(Board::EARLY_NTSC, &cart, 1);
    let mut reference = machine(Board::EARLY_NTSC, &cart, 2);
    let mut debugger = Inspect::trace(Breakpoint, TableKind::Fast);
    debugger.stopping = true;
    let target = Time::md(85_000);
    let result = md.run_stoppable(
        &mut debugger,
        target,
        &mut md.slot(),
        &mut md.slot(),
        &mut (),
        &mut (),
    );
    let RunOutcome::Stopped { cut, stops } = result else {
        panic!("{result:?}");
    };
    assert_eq!(&md.work_ram()[0x1234..0x1236], &[0, 0]);
    let mut ordinary = Inspect::trace(Breakpoint, TableKind::Fast);
    assert_eq!(
        reference.run_until(&mut ordinary, cut, &mut reference.slot()),
        RunOutcome::Reached(cut)
    );
    for (debugged, normal) in debugger
        .counters
        .masters
        .iter()
        .zip(ordinary.counters.masters)
    {
        assert_eq!(debugged.lookahead, 0);
        assert_eq!(debugged.cycles, normal.cycles);
        assert_eq!(debugged.grants, normal.grants);
        assert_eq!(debugged.posts, normal.posts);
    }
    assert_eq!(debugger.counters.buses, ordinary.counters.buses);
    let mut exact = machine(Board::EARLY_NTSC, &cart, 3);
    let mut exact_debugger = Inspect::trace(Breakpoint, TableKind::Exact);
    exact_debugger.stopping = true;
    assert!(matches!(
        exact.run_stoppable(&mut exact_debugger, target, &mut exact.slot(), &mut exact.slot(), &mut (), &mut ()),
        RunOutcome::Stopped { cut: exact_cut, .. } if exact_cut == cut
    ));
    let (mut scratch, mut cache) = md.hash_tools();
    assert_eq!(
        reference.state_hash(&mut scratch, &mut cache).unwrap(),
        md.state_hash(&mut scratch, &mut cache).unwrap()
    );
    assert_eq!(stops.len(), 1);
    debugger.resume.replace(&stops);
    assert_eq!(
        md.run_stoppable(
            &mut debugger,
            target,
            &mut md.slot(),
            &mut md.slot(),
            &mut (),
            &mut ()
        ),
        RunOutcome::Reached(target)
    );
    assert_eq!(&md.work_ram()[0x1234..0x1236], &[0x98, 0x57]);
}

// ADR-0008 test 14 on cycles that do look ahead without the probe: the
// Z80 runs from its own RAM up to the write the probe stops at.
#[test]
fn a_stopping_probe_disables_lookaheads_that_run_without_it() {
    struct Breakpoint;
    impl top_core::Rewind for Breakpoint {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }
    impl Observer for Breakpoint {
        type Reason = Vec<top_core::RuleMatch<()>>;
        const ENABLED: bool = true;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            if !resumed
                && matches!(
                    event,
                    ProbeEvent::Before {
                        master: 1,
                        addr: 0x1001,
                        kind: top_bus::CycleKind::Write,
                        ..
                    }
                )
            {
                Flow::Stop(vec![top_core::RuleMatch {
                    rule_id: 1,
                    reason: (),
                }])
            } else {
                Flow::Continue
            }
        }
    }
    let cart = rom();
    let target = Time::md(85_000);
    let stopped = |table| {
        let mut md = machine(Board::EARLY_NTSC, &cart, 1);
        let mut debugger = Inspect::trace(Breakpoint, table);
        debugger.stopping = true;
        let result = md.run_stoppable(
            &mut debugger,
            target,
            &mut md.slot(),
            &mut md.slot(),
            &mut (),
            &mut (),
        );
        let RunOutcome::Stopped { cut, .. } = result else {
            panic!("{result:?}");
        };
        (cut, debugger.counters)
    };
    let (cut, armed) = stopped(TableKind::Fast);
    assert_eq!(stopped(TableKind::Exact).0, cut);
    let mut reference = machine(Board::EARLY_NTSC, &cart, 2);
    let mut free = Inspect::trace(Breakpoint, TableKind::Fast);
    assert_eq!(
        reference.run_until(&mut free, cut, &mut reference.slot()),
        RunOutcome::Reached(cut)
    );
    assert!(armed.masters.iter().all(|master| master.lookahead == 0));
    assert!(free.counters.masters[0].lookahead > 0);
    assert!(free.counters.masters[1].lookahead > 0);
    for (armed, free) in armed.masters.iter().zip(free.counters.masters) {
        assert_eq!(armed.cycles, free.cycles);
        assert_eq!(armed.grants, free.grants);
    }
}

#[test]
fn tmss_boot_rom_repeats_until_d0_selects_cartridge() {
    let mut cart = header();
    // MOVE.W $000900,D0 / select external ROM from the low byte lane /
    // MOVE.W $000900,D1 / STOP. Both sources carry the continuation.
    emit(&mut cart, &[0x3039, 0, 0x0900]);
    write(&mut cart, 0x00a1_4101, 1, false);
    emit(&mut cart, &[0x3239, 0, 0x0900, 0x4e72, 0x2700, 0x4e71]);
    let mut firmware = cart.clone();
    firmware.resize(0x800, 0);
    cart.resize(0x900, 0);
    emit(&mut cart, &[0xbeef]);
    let board = Board {
        tmss: true,
        boot_tmss: true,
        version: 1,
        ..Board::EARLY_NTSC
    };
    let mut md = top_core::System::<top_core::Md>::power_on(
        board,
        cart.into_boxed_slice(),
        firmware.into_boxed_slice(),
        std::num::NonZeroU64::MIN,
    )
    .unwrap();
    md.run_until(&mut Play, Time::md(8000), &mut md.slot());
    let regs = md.main_registers();
    assert_eq!(regs.d[0] & 0xffff, 0x3039);
    assert_eq!(regs.d[1] & 0xffff, 0xbeef);
}

#[test]
fn recursive_bridge_wait_reserves_both_buses_until_reset() {
    let mut rom = header();
    let mut sound = Vec::new();
    // Select bank $140, then try to read the sound aperture through itself.
    for bit in [0, 0, 0, 0, 0, 0, 1, 0, 1] {
        sound.extend([0x3e, bit, 0x32, 0x00, 0x60]);
    }
    sound.extend([0x3a, 0x00, 0x80, 0x76]);
    sound_boot(&mut rom, &sound);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);

    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let hung = Time::md(40_000);
    md.run_until(&mut trace, hung, &mut md.slot());
    let waiting = |reservations: &[Reservation]| {
        reservations
            .iter()
            .rev()
            .find(|entry| entry.master == 1 && entry.end.is_none())
            .copied()
            .unwrap()
    };
    assert_eq!(
        waiting(&trace.obs.reservations[Resource::Main as usize]),
        waiting(&trace.obs.reservations[Resource::Sound as usize]),
    );
    assert!(
        !trace.obs.masters[1]
            .iter()
            .any(|event| { matches!(event, Event::Cycle { addr: 0x8000, .. }) })
    );
    // Submit the release first to exercise insertion by timestamp.
    md.submit_reset(Time::md(40_729), false).unwrap();
    md.submit_reset(Time::md(40_013), true).unwrap();
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    let mut restore = machine(Board::EARLY_NTSC, &rom, 2);
    restore.load(&mut slot).unwrap();
    let end = Time::md(45_000);
    md.run_until(&mut trace, end, &mut md.slot());
    restore.run_until(&mut Play, end, &mut restore.slot());
    let (mut scratch, mut cache) = md.hash_tools();
    assert_eq!(
        md.state_hash(&mut scratch, &mut cache).unwrap(),
        restore.state_hash(&mut scratch, &mut cache).unwrap()
    );
    assert!(
        trace.obs.masters[0].iter().any(|event| {
            matches!(event, Event::Cycle { addr: 0, grant, .. } if *grant >= 40_729)
        })
    );
}

extern crate alloc;
#[path = "support/sample_points.rs"]
mod sample_points;
use sample_points::sample_point_rom;

#[test]
fn sample_points_lockstep() {
    let rom = sample_point_rom();
    let target = Time::md(520_000);
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let mut exact = machine(board, &rom, 1);
        let mut fast = machine(board, &rom, 2);
        let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
        e.steps = NonZeroU32::MIN;
        let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
        assert_eq!(
            exact.run_until(&mut e, target, &mut exact.slot()),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            fast.run_until(&mut f, target, &mut fast.slot()),
            RunOutcome::Reached(target)
        );
        for master in 0..2 {
            let first = e.obs.masters[master]
                .iter()
                .zip(&f.obs.masters[master])
                .position(|(a, b)| a != b);
            assert_eq!(
                first.map(|at| (e.obs.masters[master][at], f.obs.masters[master][at])),
                None,
                "master {master}"
            );
        }
        assert_eq!(e.obs.masters, f.obs.masters);
        assert_eq!(e.obs.resources, f.obs.resources);
        assert_eq!(e.obs.reservations, f.obs.reservations);
        // The program reached its end and its probe of BUSACK read both
        // answers, so requests met a Z80 that granted and one that had not.
        assert!(f.obs.masters[0].iter().any(|event| {
            matches!(
                event,
                Event::Cycle {
                    kind: top_bus::CycleKind::Write,
                    addr: 0x00ff_01f6,
                    ..
                }
            )
        }));
        let probes: Vec<u8> = (0..126).map(|i| fast.work_ram()[4 * i] & 1).collect();
        assert!(probes.contains(&0) && probes.contains(&1));
        let halts = f.obs.masters[1]
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::Cycle {
                        kind: top_bus::CycleKind::Fetch,
                        addr: 0x000f,
                        ..
                    }
                )
            })
            .count();
        assert!(halts >= 8, "the Z80 halted {halts} times");
        let (mut scratch, mut cache) = fast.hash_tools();
        let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(fast.state_hash(&mut scratch, &mut cache).unwrap(), expected);

        let mut split = machine(board, &rom, 3);
        let mut exact_split = machine(board, &rom, 4);
        let mut stepped = Inspect::trace(top_core::Silent, TableKind::Exact);
        stepped.steps = NonZeroU32::MIN;
        let mut at = 0;
        let mut seed = 0x2545_f491_u32 ^ u32::from(reverse_priority);
        while at < target.edge {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Every tick inside one window, coarse cuts elsewhere.
            let step = if (200_000..203_000).contains(&at) {
                1
            } else {
                u64::from(seed >> 8) % 977 + 1
            };
            at = (at + step).min(target.edge);
            let cut = Time::md(at);
            assert_eq!(
                split.run_until(&mut Play, cut, &mut split.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact_split.run_until(&mut stepped, cut, &mut exact_split.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact_split.state_hash(&mut scratch, &mut cache).unwrap(),
                split.state_hash(&mut scratch, &mut cache).unwrap(),
                "exact and fast state at cut {at}",
            );
        }
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
    }
}

#[test]
fn host_queue_refuses_past_full_and_unreachable_events() {
    use top_core::SubmitError;
    let mut rom = header();
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    md.run_until(&mut Play, Time::md(1000), &mut md.slot());
    assert_eq!(md.submit_reset(Time::md(999), true), Err(SubmitError::Past));
    assert_eq!(
        md.submit_reset(Time::md(u64::MAX), true),
        Err(SubmitError::Invalid)
    );
    let (mut scratch, mut cache) = md.hash_tools();
    let untouched = md.state_hash(&mut scratch, &mut cache).unwrap();
    // An event at the cut is accepted: the cut comes before every change at it.
    for i in 0..64 {
        md.submit_reset(Time::md(1000 + i / 2), i % 2 == 0).unwrap();
    }
    assert_ne!(md.state_hash(&mut scratch, &mut cache).unwrap(), untouched);
    let full = md.state_hash(&mut scratch, &mut cache).unwrap();
    assert_eq!(
        md.submit_reset(Time::md(5000), false),
        Err(SubmitError::Full)
    );
    assert_eq!(md.state_hash(&mut scratch, &mut cache).unwrap(), full);
    // A run to a target after the earliest pending event makes room for it.
    md.run_until(&mut Play, Time::md(1001), &mut md.slot());
    md.submit_reset(Time::md(5000), false).unwrap();
    md.submit_reset(Time::md(5000), false).unwrap();
    assert_eq!(
        md.submit_reset(Time::md(5000), false),
        Err(SubmitError::Full)
    );
}

fn pcm_driver_init() -> Vec<u8> {
    let mut sound = vec![0xf3, 0x21, 0x00, 0x40, 0x36, 0x2b];
    sound.extend([0; 32]);
    sound.extend([0x23, 0x36, 0x80]);
    sound.extend([0; 32]);
    sound.extend([0x2b, 0x36, 0x2a]);
    sound.extend([0; 32]);
    sound.extend([0x23, 0x0e, 0]); // HL = DAC data port, C = alternating value.
    sound
}

// crates/top-core/src/md/board.rs bank-access amendment: single-source (BlastEm) timing, not a
// hardware golden. Four bank bytes add 12 T to this authored 214-T loop.
fn pcm_bank_rom(busy: bool, pop: bool) -> (Vec<u8>, u32) {
    let mut rom = header();
    let mut sound = pcm_driver_init();
    let start = sound.len();
    if pop {
        // Two separate byte reads per POP. Reset SP each loop.
        sound.extend([0x31, 0x00, 0x80, 0xd1, 0xd1]);
    } else {
        for _ in 0..4 {
            sound.extend([0x3a, 0x00, 0x80]);
        }
    }
    sound.extend([0x79, 0xee, 0x80, 0x4f, 0x77]);
    sound.extend([0; 32]);
    sound.push(0x18);
    sound.push(
        i8::try_from(i16::try_from(start).unwrap() - i16::try_from(sound.len()).unwrap() - 1)
            .unwrap()
            .to_ne_bytes()[0],
    );
    sound_boot(&mut rom, &sound);
    let main_start = u32::try_from(rom.len()).unwrap();
    if busy {
        // Long enough that every measured main cycle is an ordinary NOP fetch.
        emit(&mut rom, &vec![0x4e71; 16_384]);
    } else {
        emit(&mut rom, &[0x4e72, 0x2700]);
    }
    (rom, main_start)
}

#[test]
fn banked_pcm_has_fixed_byte_cost_and_main_steal() {
    let board = Board {
        external_refresh: None,
        ..Board::EARLY_NTSC
    };
    for pop in [false, true] {
        let mut writes = Vec::new();
        for busy in [false, true] {
            let (rom, main_start) = pcm_bank_rom(busy, pop);
            let mut sys = machine(board, &rom, 1);
            let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
            let end = Time::md(700_000);
            assert_eq!(
                sys.run_until(&mut bounded::Bounded::new(&mut trace), end, &mut sys.slot()),
                RunOutcome::Reached(end)
            );
            let dac: Vec<_> = trace.obs.masters[1]
                .iter()
                .filter_map(|e| match e {
                    Event::Cycle {
                        addr: 0x4001,
                        kind: top_bus::CycleKind::Write,
                        effect,
                        ..
                    } => Some(*effect),
                    _ => None,
                })
                .skip(10)
                .collect();
            assert!(dac.len() > 40);
            // POP loop: 10 + 2*10 instead of 4*13 ordinary T.
            let clocks = if pop { 204 } else { 226 };
            assert!(
                dac.windows(2).all(|p| p[1] - p[0] == clocks * 45),
                "busy={busy}, pop={pop}: {:?}",
                &dac[..10]
            );
            for e in &trace.obs.masters[1] {
                if let Event::Cycle {
                    addr: 0x8000..=0xffff,
                    request,
                    end,
                    ..
                } = e
                {
                    assert_eq!(end - request, 6 * 45);
                }
            }
            if busy {
                let fetches: Vec<_> = trace.obs.masters[0]
                    .iter()
                    .filter_map(|e| match e {
                        Event::Cycle {
                            kind: top_bus::CycleKind::Fetch,
                            addr,
                            request,
                            ..
                        } if *addr >= main_start + 8 => Some(*request),
                        _ => None,
                    })
                    .collect();
                assert!(fetches.len() > 1000);
                assert!(
                    fetches
                        .windows(2)
                        .all(|p| [4 * 21, 12 * 21].contains(&(p[1] - p[0])))
                );
                let lost: u64 = fetches.windows(2).map(|p| p[1] - p[0] - 4 * 21).sum();
                let bytes = trace.obs.reservations[0]
                    .iter()
                    .filter(|r| {
                        r.master == 1
                            && r.grant.edge > fetches[0]
                            && r.end.unwrap().edge < *fetches.last().unwrap()
                    })
                    .count();
                assert_eq!(lost, bytes as u64 * 8 * 21);
            }
            writes.push(dac.windows(2).map(|p| p[1] - p[0]).collect::<Vec<_>>());
        }
        assert_eq!(writes[0][..40], writes[1][..40]);
    }
}

#[test]
fn banked_pcm_budget_survives_each_handoff_cut() {
    let (rom, _) = pcm_bank_rom(true, true);
    let board = Board {
        external_refresh: None,
        ..Board::EARLY_NTSC
    };
    let mut reference = machine(board, &rom, 1);
    let mut split = machine(board, &rom, 2);
    let mut restored = machine(board, &rom, 3);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let end = Time::md(150_000);
    assert_eq!(
        reference.run_until(
            &mut bounded::Bounded::new(&mut trace),
            end,
            &mut reference.slot()
        ),
        RunOutcome::Reached(end)
    );
    let (start, stop) = trace.obs.masters[1]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle {
                addr: 0x8000..=0xffff,
                request,
                end,
                ..
            } => Some((*request, *end)),
            _ => None,
        })
        .nth(10)
        .unwrap();
    let mut saved = split.slot();
    let (mut scratch, mut cache) = reference.hash_tools();
    for edge in start - 2..=stop + 2 {
        let cut = Time::md(edge);
        assert_eq!(
            split.run_until(
                &mut bounded::Bounded::new(&mut Play),
                cut,
                &mut split.slot()
            ),
            RunOutcome::Reached(cut)
        );
        split.save(&mut saved).unwrap();
        restored.load(&mut saved).unwrap();
        assert_eq!(
            restored.run_until(
                &mut bounded::Bounded::new(&mut Play),
                end,
                &mut restored.slot()
            ),
            RunOutcome::Reached(end)
        );
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            reference.state_hash(&mut scratch, &mut cache).unwrap(),
            "cut {edge}"
        );
    }
}

#[test]
fn banked_rom_bytes_reach_the_dac_under_main_fetch_pressure() {
    let mut rom = header();
    let mut sound = pcm_driver_init();
    // LD DE,$F000; LD A,(DE); LD (HL),A; INC DE; JR back to the read.
    sound.extend([0x11, 0x00, 0xf0, 0x1a, 0x77, 0x13, 0x18, 0xfb]);
    sound_boot(&mut rom, &sound);
    let busy_start = rom.len();
    emit(&mut rom, &[0x4e71; 64]);
    emit(&mut rom, &[0x6000, 0xff7e]); // Back across 64 NOPs.
    assert_eq!(rom.len() - busy_start, 132);
    rom.resize(0x8000, 0);
    let expected: Vec<_> = (0_u8..=255)
        .cycle()
        .take(4096)
        .map(|i| i.wrapping_mul(37) ^ 0xa5)
        .collect();
    rom[0x7000..0x8000].copy_from_slice(&expected);
    let mut sys = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let end = Time::md(400_000);
    assert_eq!(
        sys.run_until(&mut bounded::Bounded::new(&mut trace), end, &mut sys.slot()),
        RunOutcome::Reached(end)
    );
    let output: Vec<_> = trace.obs.masters[1]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle {
                addr: 0x4001,
                kind: top_bus::CycleKind::Write,
                data,
                effect,
                ..
            } => Some((data.to_le_bytes()[0], *effect)),
            _ => None,
        })
        .skip(1)
        .collect(); // Skip the DAC-enable data write.
    assert!(output.len() > 200);
    assert_eq!(
        output.iter().map(|o| o.0).collect::<Vec<_>>(),
        expected[..output.len()]
    );
    // Ordinary 32 T + one separately serviced bank byte's 3 T.
    assert!(output.windows(2).all(|p| p[1].1 - p[0].1 == 35 * 45));
}

#[test]
fn banked_reads_wait_for_committed_e_synchronised_iack() {
    let mut rom = header();
    // HINT autovector points at our own RTE, outside the startup program.
    rom[0x70..0x74].copy_from_slice(&0x80_u32.to_be_bytes());
    rom[0x80..0x82].copy_from_slice(&0x4e73_u16.to_be_bytes());
    sound_boot(&mut rom, &[0x3a, 0, 0x80, 0x18, 0xfb]);
    for value in [0x8010, 0x8144, 0x8a00] {
        write(&mut rom, 0xc0_0004, value, true);
    }
    emit(&mut rom, &[0x46fc, 0x2000, 0x60fe]);
    let mut sys = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let end = Time::md(3_000_000);
    assert_eq!(
        sys.run_until(&mut bounded::Bounded::new(&mut trace), end, &mut sys.slot()),
        RunOutcome::Reached(end)
    );
    assert!(trace.obs.masters[0].iter().any(|e| matches!(e,
        Event::Cycle { kind: top_bus::CycleKind::Iack, grant, end, .. } if end-grant > 6*45)));
    let delayed: Vec<_> = trace.obs.masters[1]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle {
                addr: 0x8000,
                request,
                grant,
                end,
                ..
            } if end - request > 6 * 45 => Some((*request, *grant, *end)),
            _ => None,
        })
        .collect();
    assert!(!delayed.is_empty());
    for (request, grant, end) in delayed {
        let ready = trace.obs.masters[0]
            .iter()
            .find_map(|e| match e {
                Event::Cycle {
                    kind: top_bus::CycleKind::Iack,
                    grant: start,
                    end: ready,
                    ..
                } if *start < request && request < *ready => Some(*ready),
                _ => None,
            })
            .expect("the pending byte waited for an already committed IACK");
        assert_eq!(grant, ready.div_ceil(45) * 45);
        assert_eq!(end - grant, 6 * 45);
    }
}
