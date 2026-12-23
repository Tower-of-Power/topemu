// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_6502::{AccessKind, Direction, Proposal, Timing};
use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent,
    av::{AudioSink, PcmBatch},
};
use top_mikey::Mikey;
use top_state::{StateError, file::Error};
use top_time::Time;

use super::{
    FIELD_MAX, Lynx, LynxBoot, LynxConfig, LynxError, LynxExt, LynxInput, LynxModel, LynxRunExt,
    LynxStateExt, Machine, board::MainCpu, owner,
};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind};

const IDLE: &[u8] = &[0x4c, 0x00, 0xfe];
const MAILBOX: &[u8] = &[0x54, 0x4f, 0x50, 0x01, 0x42];

pub(super) fn boot(model: LynxModel, seed: u64, code: &[u8], cart: &[u8]) -> System<Lynx> {
    let mut rom = [0xea; 512];
    rom[..code.len()].copy_from_slice(code);
    rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    System::lynx_power_on(
        LynxConfig {
            model,
            seed,
            ..LynxConfig::default()
        },
        LynxBoot::synthetic(rom),
        cart,
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Put the machine in a state the guest would take long to reach.
pub(super) fn tamper<T>(system: &mut System<Lynx>, op: impl FnOnce(&mut Machine) -> T) -> T {
    system.access(&owner::KEY).with_auxiliary(op)
}

fn fixture(code: &[u8]) -> System<Lynx> {
    let mut system = boot(LynxModel::LynxII, 0x393, code, &vec![0; 65536]);
    tamper(&mut system, |machine| {
        machine.bus.mikey = Mikey::power_on(true, 0);
    });
    system
}

pub(super) fn until(system: &mut System<Lynx>, edge: u64) {
    let mut slot = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::lynx(edge), &mut slot),
        RunOutcome::Reached(_)
    ));
}

pub(super) fn positional(system: &System<Lynx>) -> Vec<u8> {
    let mut bytes = vec![0; system.lynx_positional_len()];
    system
        .lynx_encode(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

#[derive(Default)]
struct Trace {
    probes: Vec<ProbeEvent>,
    cycles: Vec<Event>,
    watch: Option<(u32, bool)>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, event: &Event) {
        self.cycles.push(*event);
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.probes.push(*event);
        let watched = match *event {
            ProbeEvent::Before { addr, .. } => self.watch == Some((addr, false)),
            ProbeEvent::After { addr, .. } => self.watch == Some((addr, true)),
            _ => false,
        };
        if watched {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for Trace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.probes.len(), self.cycles.len())
    }

    fn rewind(&mut self, &(probes, cycles): &Self::Mark) {
        self.probes.truncate(probes);
        self.cycles.truncate(cycles);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn capture(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Trace>,
    edge: u64,
    pcm: &mut Pcm,
) -> RunOutcome<()> {
    let mut recovery = system.slot();
    let mut endpoint = system.slot();
    system.run_lynx_stoppable_with_audio(
        inspect,
        Time::lynx(edge),
        &mut recovery,
        &mut endpoint,
        pcm,
    )
}

fn armed(watch: Option<(u32, bool)>) -> Inspect<Trace> {
    let mut inspect = Inspect::trace(
        Trace {
            watch,
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    inspect
}

pub(super) fn check_tie(
    make: impl Fn() -> System<Lynx>,
    tick: u64,
    check: impl Fn(&System<Lynx>, bool),
) {
    let mut split = make();
    let mut restore = split.slot();
    let mut cumulative = armed(None);
    let mut pcm = Pcm::default();
    for cut in [tick - 1, tick, tick + 1] {
        assert!(matches!(
            capture(&mut split, &mut cumulative, cut, &mut pcm),
            RunOutcome::Reached(_)
        ));
        check(&split, cut > tick);
        let mut straight = make();
        let mut straight_pcm = Pcm::default();
        let mut recovery = straight.slot();
        assert!(matches!(
            straight.run_lynx_with_audio(Time::lynx(cut), &mut recovery, &mut straight_pcm),
            RunOutcome::Reached(_)
        ));
        assert_eq!(positional(&split), positional(&straight));
        assert_eq!(pcm, straight_pcm);

        let mut single = armed(None);
        let mut one = make();
        assert!(matches!(
            capture(&mut one, &mut single, cut, &mut Pcm::default()),
            RunOutcome::Reached(_)
        ));
        assert_eq!(cumulative.obs.cycles, single.obs.cycles);
        assert_eq!(cumulative.obs.probes, single.obs.probes);

        split.save(&mut restore).unwrap();
        until(&mut split, cut + 1);
        split.load(&mut restore).unwrap();
        assert_eq!(positional(&split), positional(&straight));
    }
}

// Stop immediately after grant for a chosen access. Its effects are still pending.
fn receipt(system: &System<Lynx>) -> Option<(Proposal, u64, Timing)> {
    match &system.machine().cpu {
        MainCpu::I(cpu) => cpu.in_flight(),
        MainCpu::II(cpu) => cpu.in_flight(),
    }
}

pub(super) fn before_access(system: &mut System<Lynx>, address: u16) -> u64 {
    let edge = system.cut().edge;
    for tick in edge..edge + 256 {
        until(system, tick + 1);
        if let Some((proposal, _, timing)) = receipt(system)
            && proposal.pin_address == address
        {
            return timing.effect.unwrap();
        }
    }
    panic!("access absent at {address:04x}")
}

#[test]
fn lynx_cpu_model_probe_cpu_lnx_test7() {
    let program = [
        0xa9, 0xff, 0x85, 0xea, 0x07, 0xea, 0xa5, 0xea, 0x85, 0x80, 0x64, 0xea, 0x87, 0xea, 0xa5,
        0xea, 0x85, 0x81, 0xa9, 0xfe, 0x85, 0xea, 0xa9, 1, 0x0f, 0xea, 3, 0x1a, 0xea, 0x03, 0x85,
        0x82, 0xa9, 1, 0x85, 0xea, 0x8f, 0xea, 3, 0x1a, 0xea, 0x03, 0x85, 0x83, 0x80, 0xfe,
    ];
    for (model, expected) in [
        (LynxModel::LynxI, [255, 0, 2, 2]),
        (LynxModel::LynxII, [254, 1, 1, 1]),
    ] {
        let mut system = boot(model, 1, &program, &vec![0; 65536]);
        until(&mut system, 1000);
        assert_eq!(&system.lynx_ram()[0x80..0x84], &expected);
    }
}

fn cycle(address: u16, kind: AccessKind, direction: Direction) -> Proposal {
    Proposal {
        id: 0,
        logical_address: address,
        pin_address: address,
        direction,
        kind,
        logical_sync: kind == AccessKind::Opcode,
        pin_sync: None,
        hold_eligible: true,
    }
}

#[test]
fn lynx_board_page_mode_and_timer_arbitration_costs() {
    let mut s = fixture(IDLE);
    tamper(&mut s, |machine| {
        let bus = &mut machine.bus;
        let fetch = |address| cycle(address, AccessKind::Opcode, Direction::Read);
        bus.board.row = Some(0x0200);
        bus.board.next_fetch = 0x0201;
        assert_eq!(bus.cost(fetch(0x0201)), 5);
        bus.board.map_written = true;
        assert_eq!(bus.cost(fetch(0x0201)), 4);
        assert_eq!(bus.cost(fetch(0x0200)), 5);
        bus.board.map = 0x80;
        assert_eq!(bus.cost(fetch(0x0201)), 5);
        assert_eq!(bus.peek(0xfff9), 0x70);
        assert_eq!(
            bus.cost(cycle(0xfd08, AccessKind::DataRead, Direction::Read)),
            6
        );
        assert_eq!(
            bus.cost(cycle(0xfd00, AccessKind::DataRead, Direction::Read)),
            20
        );
        assert_eq!(
            bus.cost(cycle(0xfc88, AccessKind::DataRead, Direction::Read)),
            8
        );
        assert_eq!(
            bus.cost(cycle(0xfcb2, AccessKind::DataRead, Direction::Read)),
            15
        );
        assert_eq!(
            bus.cost(cycle(0xfcb3, AccessKind::DataWrite, Direction::Write(0))),
            5
        );
    });
}

fn timer_primed(tick: u64, mask: u8) -> Mikey {
    // At the cut after grant, arrange for the tap on the already selected effect.
    let mut m = Mikey::power_on(true, 0);
    for _ in 0..(16 - tick % 16) % 16 {
        m.tick_timers();
    }
    m.write(1, mask, false);
    m
}

#[test]
fn lynx_tie_timer_borrow_and_cpu_reg_access() {
    let make = || {
        let mut s = fixture(&[0xad, 0x02, 0xfd, 0x80, 0xfe]);
        let tick = before_access(&mut s, 0xfd02);
        let delta = tick - s.cut().edge;
        let mut m = timer_primed(delta + 1, 0x18);
        m.write(0, 42, false);
        tamper(&mut s, |machine| machine.bus.mikey = m);
        s
    };
    let tick = receipt(&make()).unwrap().2.effect.unwrap();
    check_tie(make, tick, |s, after| {
        assert_eq!(s.lynx_peek(0xfd02), if after { 42 } else { 0 });
    });
    let mut s = make();
    until(&mut s, tick + 2);
    assert_eq!(s.lynx_registers().a, 42);
}

#[test]
fn lynx_tie_prescaler_domain_and_slot_order() {
    let make = || {
        let mut s = fixture(IDLE);
        tamper(&mut s, |machine| {
            let m = &mut machine.bus.mikey;
            m.write(1, 0x88, false); // Domain 0 fires at phase 17.
            m.write(9, 0x89, false); // Domain 1 also fires at phase 17.
            m.write(17, 0x0f, false); // T4 accepts the queued T2 borrow, slot 4.
            m.write(5, 0x8f, false); // Audio ring's return is serviced at slot 1.
            m.audio3_borrow();
        });
        s
    };
    check_tie(make, 15, |s, after| {
        assert_eq!(s.lynx_peek(0xfd80) & 5, if after { 5 } else { 0 });
        assert_eq!(s.lynx_peek(0xfd80) & 2 != 0, after);
    });

    let phase_120 = || {
        let mut s = fixture(IDLE);
        tamper(&mut s, |machine| {
            let m = &mut machine.bus.mikey;
            m.write(1, 0x8b, false); // Domain 3.
            m.write(9, 0x8c, false); // Domain 4.
        });
        s
    };
    check_tie(phase_120, 118, |s, after| {
        assert_eq!(s.lynx_peek(0xfd80) & 5, if after { 5 } else { 0 });
        assert_eq!(s.machine().bus.board.fields, u64::from(after));
    });
}

#[test]
fn lynx_tie_timer0_borrow_and_timer2_link() {
    let make = || {
        let mut s = fixture(IDLE);
        tamper(&mut s, |machine| {
            let m = &mut machine.bus.mikey;
            m.write(1, 0x18, false);
            m.write(9, 0x9f, false);
        });
        s
    };
    check_tie(make, 15, |s, after| {
        assert_eq!(s.machine().bus.board.fields, u64::from(after));
        assert_eq!(s.lynx_peek(0xfd80) & 4, 0);
    });
    check_tie(make, 16, |s, after| {
        assert_eq!(s.lynx_peek(0xfd80) & 4 != 0, after);
    });
}

#[test]
fn lynx_tie_irq_latch_and_cpu_intrst_intset() {
    for reg in [0x80, 0x81] {
        let make = || {
            let mut s = fixture(&[0xa9, 1, 0x8d, reg, 0xfd, 0x80, 0xfe]);
            let tick = before_access(&mut s, u16::from_le_bytes([reg, 0xfd]));
            let mikey = timer_primed(tick - s.cut().edge + 1, 0x88);
            tamper(&mut s, |machine| machine.bus.mikey = mikey);
            s
        };
        let tick = receipt(&make()).unwrap().2.effect.unwrap();
        check_tie(make, tick, |s, after| {
            assert_eq!(s.lynx_peek(0xfd80), u8::from(after && reg == 0x81));
            assert_eq!(s.lynx_peek(0xfd03) & 8 != 0, after);
        });
    }
}

#[test]
fn lynx_tie_dram_refresh_and_cpu_page_mode() {
    let make = || {
        let mut s = fixture(&[0x9c, 0xf9, 0xff, 0x4c, 0x03, 0xfe]);
        until(&mut s, 250);
        s
    };
    check_tie(make, 256, |s, after| {
        let bus = &s.machine().bus;
        assert_eq!(bus.board.bus_until > s.cut().edge, after);
        if after {
            assert_eq!(bus.board.row, None);
        }
    });
}

fn frame_timers(s: &mut System<Lynx>, backup: u8) {
    tamper(s, |machine| {
        let m = &mut machine.bus.mikey;
        m.write(0, backup, false);
        m.write(1, 0x18, false);
        m.write(8, 104, false);
        m.write(9, 0x9f, false);
    });
}

#[test]
fn lynx_cut_predict_standard_50_60_75hz() {
    for (backup, expected) in [(189, 319_200), (158, 267_120), (126, 213_360)] {
        let mut s = fixture(IDLE);
        frame_timers(&mut s, backup);
        until(&mut s, 15);
        let field = s.lynx_field();
        assert_eq!(field.target.edge - field.start.edge, expected);
        until(&mut s, field.target.edge);
        assert!(s.lynx_field_info(field).unwrap().aligned);
        assert_eq!(s.machine().bus.board.fields, 1);
    }
}

#[test]
fn lynx_cut_midframe_retime_keeps_target() {
    let mut s = fixture(&[0xa9, 189, 0x8d, 0, 0xfd, 0x80, 0xfe]);
    frame_timers(&mut s, 158);
    until(&mut s, 15);
    let field = s.lynx_field();
    let mut slot = s.slot();
    assert!(
        matches!(s.run_lynx_field(field, &mut slot, &mut ()), RunOutcome::Reached(t) if t == field.target)
    );
    assert!(!s.lynx_field_info(field).unwrap().aligned);
    assert_eq!(s.lynx_peek(0xfd00), 189);
    let next = s.next_frame_cut();
    until(&mut s, next.edge);
    let aligned = s.lynx_field();
    until(&mut s, aligned.target.edge);
    assert!(s.lynx_field_info(aligned).unwrap().aligned);
}

#[test]
fn lynx_cut_stalled_timers_cap_preserves_pcm_and_effects() {
    for case in 0..3 {
        let mut s = fixture(&[0xa9, 3, 0x85, 0x42, 0x80, 0xfe]);
        tamper(&mut s, |machine| {
            let m = &mut machine.bus.mikey;
            match case {
                0 => {}
                1 => {
                    m.write(1, 0x18, false);
                    m.write(0x92, 0x0d, false);
                }
                _ => {
                    m.write(0, 255, false);
                    m.write(2, 255, false);
                    m.write(1, 0x1e, false);
                    m.write(8, 255, false);
                    m.write(10, 255, false);
                    m.write(9, 0x1f, false);
                }
            }
        });
        let field = s.lynx_field();
        assert_eq!(field.target.edge, FIELD_MAX);
        let mut out = Pcm::default();
        let mut slot = s.slot();
        assert!(matches!(
            s.run_lynx_field(field, &mut slot, &mut out),
            RunOutcome::Reached(_)
        ));
        assert_eq!(out.0.len(), 1199);
        assert_eq!(out.0[1198], (1198, [0; 2]));
        assert_eq!(s.lynx_ram()[0x42], 3);
        assert!(!s.lynx_field_info(field).unwrap().aligned);
        assert_eq!(s.lynx_peek(0xfd80) & 4, 0);
    }
}

#[test]
fn lynx_cut_debugger_stop_retains_target_and_prefix() {
    let code = [0xa2, 40, 0xca, 0xd0, 0xfd, 0xa9, 7, 0x85, 0x42, 0x80, 0xfc];
    for post in [false, true] {
        let mut s = fixture(&code);
        let field = s.lynx_field();
        let old = s.lynx_peek(0x42);
        let mut inspect = armed(Some((0x42, post)));
        let mut pcm = Pcm::default();
        let RunOutcome::Stopped { cut, stops } =
            capture(&mut s, &mut inspect, field.target.edge, &mut pcm)
        else {
            panic!("watchpoint did not stop")
        };
        assert_eq!(stops[0].pending, !post);
        assert!(!pcm.0.is_empty());
        assert_eq!(s.lynx_peek(0x42), if post { 7 } else { old });
        inspect.resume.replace(&stops);
        assert!(
            matches!(capture(&mut s, &mut inspect, field.target.edge, &mut pcm), RunOutcome::Stopped { cut: next, .. } if next.edge > cut.edge)
        );
        inspect.obs.watch = None;
        assert!(
            matches!(capture(&mut s, &mut inspect, field.target.edge, &mut pcm), RunOutcome::Reached(t) if t == field.target)
        );

        let mut play = fixture(&code);
        let mut straight = Pcm::default();
        let mut slot = play.slot();
        assert!(matches!(
            play.run_lynx_field(field, &mut slot, &mut straight),
            RunOutcome::Reached(_)
        ));
        assert_eq!(positional(&s), positional(&play));
        assert_eq!(pcm, straight);
    }
}

fn check_cart_and_bll_state_roundtrip() {
    let mut eeprom_nvram_lnx = vec![0u8; 64 + 256];
    eeprom_nvram_lnx[..10].copy_from_slice(&[b'L', b'Y', b'N', b'X', 0, 1, 32, 0, 1, 0]);
    eeprom_nvram_lnx[0x3c] = 1; // 93C46 x16
    let mut cart_sys = boot(LynxModel::LynxII, 0x401, IDLE, &eeprom_nvram_lnx);
    assert!(cart_sys.lynx_import_eeprom(Some(&[0x34, 0x12])).is_ok());
    assert!(cart_sys.lynx_import_nvram(Some(&[0xab, 0xcd])).is_ok());
    until(&mut cart_sys, 120);
    let cart_expected = positional(&cart_sys);
    let mut cart_slot = cart_sys.slot();
    cart_sys.save(&mut cart_slot).unwrap();
    let mut cart_tools = cart_sys.lynx_file_tools().unwrap();
    let mut cart_file = vec![0; cart_tools.bound];
    let cart_written = cart_sys.lynx_save_file(&mut cart_file, &mut cart_tools);
    until(&mut cart_sys, 240);
    cart_sys.load(&mut cart_slot).unwrap();
    assert_eq!(positional(&cart_sys), cart_expected);
    assert_eq!(&cart_sys.lynx_eeprom_bytes().unwrap()[..2], &[0x34, 0x12]);
    assert_eq!(cart_sys.lynx_peek(0xfcb3), 0xab);
    until(&mut cart_sys, 240);
    cart_sys
        .lynx_decode(&cart_expected, &mut cart_sys.state_scratch())
        .unwrap();
    assert_eq!(positional(&cart_sys), cart_expected);
    match cart_written {
        Ok(len) => {
            until(&mut cart_sys, 240);
            cart_sys
                .lynx_load_file(&cart_file[..len], &mut cart_tools)
                .unwrap();
            assert_eq!(positional(&cart_sys), cart_expected);
        }
        Err(Error::SchemaDrift(key)) => {
            assert!(matches!(
                &key.tag,
                b"LXBD" | b"65SC" | b"MIKY" | b"SUZY" | b"LXCT"
            ));
        }
        Err(error) => panic!("unexpected File error: {error:?}"),
    }

    let bll_payload = [0xa9, 0x42, 0x85, 0x80, 0x80, 0xfe];
    let mut bll_img = Vec::with_capacity(10 + bll_payload.len());
    bll_img.extend_from_slice(&[0x80, 0x08, 0x04, 0x00, 0x00, 16]);
    bll_img.extend_from_slice(b"BS93");
    bll_img.extend_from_slice(&bll_payload);
    let mut bll_sys =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll_img, NonZeroU64::MIN)
            .unwrap();
    until(&mut bll_sys, 80);
    assert_eq!(bll_sys.lynx_ram()[0x80], 0x42);
    let bll_expected = positional(&bll_sys);
    let mut bll_slot = bll_sys.slot();
    bll_sys.save(&mut bll_slot).unwrap();
    let mut bll_tools = bll_sys.lynx_file_tools().unwrap();
    let mut bll_file = vec![0; bll_tools.bound];
    let bll_written = bll_sys.lynx_save_file(&mut bll_file, &mut bll_tools);
    until(&mut bll_sys, 160);
    bll_sys.load(&mut bll_slot).unwrap();
    assert_eq!(positional(&bll_sys), bll_expected);
    until(&mut bll_sys, 160);
    bll_sys
        .lynx_decode(&bll_expected, &mut bll_sys.state_scratch())
        .unwrap();
    assert_eq!(positional(&bll_sys), bll_expected);
    match bll_written {
        Ok(len) => {
            until(&mut bll_sys, 160);
            bll_sys
                .lynx_load_file(&bll_file[..len], &mut bll_tools)
                .unwrap();
            assert_eq!(positional(&bll_sys), bll_expected);
        }
        Err(Error::SchemaDrift(key)) => {
            assert!(matches!(
                &key.tag,
                b"LXBD" | b"65SC" | b"MIKY" | b"SUZY" | b"LXCT"
            ));
        }
        Err(error) => panic!("unexpected File error: {error:?}"),
    }
}

#[test]
fn lynx_state_slot_positional_file_roundtrip() {
    let mut s = fixture(IDLE);
    until(&mut s, 257); // Refresh overlaps a CPU receipt.
    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    let expected = positional(&s);
    let mut file_tools = s.lynx_file_tools().unwrap();
    let mut file = vec![0; file_tools.bound];
    let written = s.lynx_save_file(&mut file, &mut file_tools);
    until(&mut s, 300);
    s.load(&mut slot).unwrap();
    assert_eq!(positional(&s), expected);
    until(&mut s, 300);
    s.lynx_decode(&expected, &mut s.state_scratch()).unwrap();
    assert_eq!(positional(&s), expected);

    match written {
        Ok(len) => {
            until(&mut s, 300);
            s.lynx_load_file(&file[..len], &mut file_tools).unwrap();
            assert_eq!(positional(&s), expected);
            file[len - 1] ^= 0x80;
            assert!(s.lynx_load_file(&file[..len], &mut file_tools).is_err());
            assert_eq!(positional(&s), expected);
        }
        // The consolidated verification pass registers the Lynx layouts.
        Err(Error::SchemaDrift(key)) => assert_eq!(key.tag, *b"LXBD"),
        Err(error) => panic!("unexpected File error: {error:?}"),
    }

    check_cart_and_bll_state_roundtrip();
}

#[test]
fn lynx_state_atomic_rejection_preserves_live_state() {
    let mut s = fixture(IDLE);
    until(&mut s, 258);
    let expected = positional(&s);
    let mut scratch = s.state_scratch();
    assert!(
        s.lynx_decode(&expected[..expected.len() - 1], &mut scratch)
            .is_err()
    );
    let other = boot(LynxModel::LynxI, 0x393, IDLE, &vec![0; 65536]);
    assert!(matches!(
        s.lynx_decode(&positional(&other), &mut scratch),
        Err(StateError::Identity)
    ));
    // BLL launch identity must never decode into a stock-boot machine.
    let mut bll_img = vec![0x80, 0x08, 0x04, 0x00, 0x00, 12, b'B', b'S', b'9', b'3'];
    bll_img.extend_from_slice(&[0x80, 0xfe]);
    let bll_sys =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll_img, NonZeroU64::MIN)
            .unwrap();
    assert!(matches!(
        s.lynx_decode(&positional(&bll_sys), &mut scratch),
        Err(StateError::Identity)
    ));
    // Bank-1 NVRAM geometry must never share launch identity with ROM-only geometry.
    let mut nvram_lnx = vec![0u8; 64 + 64];
    nvram_lnx[..10].copy_from_slice(&[b'L', b'Y', b'N', b'X', 0, 1, 32, 0, 1, 0]);
    let nvram_sys = boot(LynxModel::LynxII, 0x393, IDLE, &nvram_lnx);
    assert_ne!(
        s.lynx_replay_fingerprint(),
        nvram_sys.lynx_replay_fingerprint()
    );
    assert!(matches!(
        s.lynx_decode(&positional(&nvram_sys), &mut scratch),
        Err(StateError::Envelope | StateError::Identity)
    ));
    // Same-block-count Bank-0 geometry mismatch must fail with StateError::Identity.
    let mut alt_geom_lnx = vec![0u8; 64 + 65536];
    alt_geom_lnx[..10].copy_from_slice(&[b'L', b'Y', b'N', b'X', 0, 2, 0, 0, 1, 0]);
    let alt_geom = boot(LynxModel::LynxII, 0x393, IDLE, &alt_geom_lnx);
    assert!(matches!(
        s.lynx_decode(&positional(&alt_geom), &mut scratch),
        Err(StateError::Identity)
    ));
    let mut tools = s.lynx_file_tools().unwrap();
    assert!(s.lynx_load_file(&[0; 128], &mut tools).is_err());
    assert_eq!(positional(&s), expected);
}

#[test]
fn lynx_cold_power_on_deterministic_seed() {
    let image = vec![0; 65536];
    let cold = |seed| boot(LynxModel::LynxII, seed, IDLE, &image);
    let mut a = cold(42);
    let mut b = cold(42);
    assert_eq!(positional(&a), positional(&b));
    assert_ne!(a.lynx_ram(), cold(43).lynx_ram());
    until(&mut a, 400);
    until(&mut b, 400);
    assert_eq!(positional(&a), positional(&b));
    let before = a.cut();
    a.submit_lynx(before, LynxInput::PowerOn).unwrap();
    until(&mut a, before.edge + 1);
    assert_eq!(a.lynx_ram(), cold(42).lynx_ram());
}

#[test]
fn lynx_firmware_slot_sha1_and_missing_refusal() {
    assert!(matches!(
        LynxBoot::from_slot(None),
        Err(LynxError::MissingBoot)
    ));
    assert!(matches!(
        LynxBoot::from_slot(Some(&[0; 511])),
        Err(LynxError::BootSize(511))
    ));
    assert!(matches!(
        LynxBoot::from_slot(Some(&[0; 512])),
        Err(LynxError::BootHash)
    ));
}

#[test]
fn lynx_synthetic_boot_cartridge_mailbox() {
    let program = [
        0xa0, 2, 0xa2, 7, 0xa9, 0, 0x8d, 0x8b, 0xfd, // Shift seven zero bits.
        0xa9, 3, 0x8d, 0x87, 0xfd, 0x8c, 0x87, 0xfd, 0xca, 0xd0, 0xf5, 0xa9, 2, 0x8d, 0x8b, 0xfd,
        0xa9, 3, 0x8d, 0x87, 0xfd, 0x8c, 0x87, 0xfd, 0xa2, 0, 0xad, 0xb2, 0xfc, 0x9d, 0x00, 0xfe,
        0xe8, 0xe0, 24, 0xd0, 0xf5, 0xa9, 4, 0x8d, 0xf9,
        0xff, // The next fetch comes from physical RAM.
    ];
    // Return from the unmapped boot overlay into the RAM-loaded cartridge.
    let mut cart = vec![0; 65536];
    let cartridge = [
        0xa9, 0x54, 0x85, 0x80, 0xa9, 0x4f, 0x85, 0x81, 0xa9, 0x50, 0x85, 0x82, 0xa9, 1, 0x85,
        0x83, 0xa9, 0x42, 0x85, 0x84, 0x80, 0xfe, 0xea, 0xea,
    ];
    cart[256..280].copy_from_slice(&cartridge);
    let mut test_boot = vec![0xea; 256];
    test_boot[..program.len()].copy_from_slice(&program);
    // Write JMP $FE00 through the still-visible boot ROM before mapping it out.
    let mut init = Vec::new();
    for (index, byte) in [0x4c, 0, 0xfe].into_iter().enumerate() {
        init.extend([0xa9, byte, 0x8d, 0x80 + u8::try_from(index).unwrap(), 0xfe]);
    }
    init.extend([0x4c, 0x60, 0xfe]);
    test_boot[program.len() - 5..program.len() - 2].copy_from_slice(&[0x4c, 0x40, 0xfe]);
    test_boot[0x40..0x40 + init.len()].copy_from_slice(&init);
    test_boot[0x7d..0x80].copy_from_slice(&[0x8d, 0xf9, 0xff]);
    test_boot[0x60..0x65].copy_from_slice(&[0xa9, 4, 0x4c, 0x7d, 0xfe]);
    let mut s = boot(LynxModel::LynxII, 1, &test_boot, &cart);
    until(&mut s, 5000);
    assert_eq!(&s.lynx_ram()[0x80..0x85], MAILBOX);
}

#[test]
#[ignore = "requires stock firmware and the locally built mailbox cartridge in TOP_CORPUS_DIR"]
fn lynx_stock_boot_cartridge_mailbox() {
    extern crate std;
    use std::{env, fs, path::PathBuf};
    let Some(corpus) = env::var_os("TOP_CORPUS_DIR").map(PathBuf::from) else {
        return;
    };
    let firmware = fs::read(corpus.join("oracles/lynx/lynxboot.img")).unwrap();
    let cart = fs::read(corpus.join("testroms/lynx/mailbox.lnx")).unwrap();
    let mut s = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        LynxBoot::from_slot(Some(&firmware)).unwrap(),
        &cart,
        NonZeroU64::MIN,
    )
    .unwrap();
    until(&mut s, 16_000_000);
    assert_eq!(&s.lynx_ram()[0x80..0x85], MAILBOX);
}

#[path = "uart_tests.rs"]
mod uart_tests;
