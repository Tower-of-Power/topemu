// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::x32::input::{self, Change};

fn idle(id: u64) -> System<S32x> {
    idle_profile::<true>(id)
}
fn idle_profile<const GRID: bool>(id: u64) -> System<S32xProfile<false, GRID>> {
    let mut m = Vec::new();
    emit(&mut m, &[0x4e72, 0x2700]);
    let mut sys =
        interrupt_machine_md_profile::<GRID>(id, [irq_writer(&[]), irq_writer(&[])], false, m);
    for master in [3, 4] {
        let req = CycleReq {
            master,
            addr: 0x4000,
            data: 15,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        sys.machine.sys.slot.link.map.irq.access(&req, true);
        for view in &mut sys.machine.sys.slot.island.receiver.views {
            view.irq.access(&req, true);
        }
    }
    sys
}

fn command(sys: &mut System<S32x>, at: u64, value: u8) {
    sys.machine.sys.slot.link.map.irq.set_command(value);
    sys.machine
        .sys
        .slot
        .island
        .receiver
        .push(Change::new(at, input::COMMAND, value));
}

// Contract B is an adopted single-source cadence, not a measured silicon latency.
#[test]
fn absolute_grid_sweep_cuts_file_restore_and_exact() {
    for write in [349, 350, 351, 699, 700, 701] {
        for stride in [1, 13, 97] {
            let mut play = idle(1);
            let mut exact = idle(2);
            let mut one = Inspect::trace(Silent, TableKind::Exact);
            run(&mut play, &mut Play, write + 1);
            run(&mut exact, &mut one, write + 1);
            command(&mut play, write, 3);
            command(&mut exact, write, 3);
            let due = if write < 350 {
                350
            } else if write < 700 {
                700
            } else {
                1050
            };
            assert_eq!(
                play.machine.sys.slot.link.map.irq.command(),
                3,
                "register is immediate"
            );
            let mut cuts: Vec<_> = (write + 2..due).step_by(stride).collect();
            cuts.extend([due, due + 1]);
            for cut in cuts {
                run(&mut play, &mut Play, cut);
                run(&mut exact, &mut one, cut);
                assert_eq!(
                    hash(&mut play),
                    hash(&mut exact),
                    "write {write}, cut {cut}"
                );
                assert_eq!(
                    play.machine.sys.slot.island.pair.irq_levels(),
                    if cut <= due { [0, 0] } else { [8, 8] }
                );
                if cut == due {
                    let mut tools = play.file_tools(0).unwrap();
                    let mut bytes = vec![0; tools.size_bound()];
                    let n = play.save_file(&mut bytes, &mut tools).unwrap();
                    play.load_file(&bytes[..n], &mut tools).unwrap();
                    assert_eq!(
                        play.machine.sys.slot.island.receiver.deadline(),
                        due,
                        "exclusive cut retains delivery"
                    );
                }
            }
        }
    }
}

#[test]
fn ordered_changes_keep_reset_pulse_and_sticky_source() {
    let mut sys = idle(1);
    run(&mut sys, &mut Play, 100);
    command(&mut sys, 99, 3);
    sys.machine
        .sys
        .slot
        .island
        .receiver
        .push(Change::new(99, input::RESET, 0));
    sys.machine
        .sys
        .slot
        .island
        .receiver
        .push(Change::new(99, input::RESET, 1));
    run(&mut sys, &mut Play, 200);
    command(&mut sys, 199, 0);
    sys.submit_irq(S32xIrq::Vertical, Time::md(210)).unwrap();
    run(&mut sys, &mut Play, 225);
    assert_eq!(
        sys.machine.sys.slot.island.pair.irq_levels(),
        [12, 12],
        "autonomous IRQ is exact inside the interval"
    );
    run(&mut sys, &mut Play, 350);
    let before = sys.machine.sys.slot.island.pair.reset_edges();
    run(&mut sys, &mut Play, 351);
    let after = sys.machine.sys.slot.island.pair.reset_edges();
    assert_ne!(before, after, "assert/release retains reset edge identity");
    assert_eq!(
        sys.machine.sys.slot.island.receiver.views[0].irq.command(),
        0
    );
}

#[test]
fn b_exact_and_legacy_first_differ_at_the_legacy_receiver_edge() {
    let mut grid = idle_profile::<true>(1);
    let mut legacy = idle_profile::<false>(2);
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    run(&mut grid, &mut one, 351);
    run(&mut legacy, &mut one, 351);
    command(&mut grid, 350, 3);
    legacy.machine.sys.slot.link.map.irq.set_command(3);
    legacy
        .machine
        .sys
        .slot
        .island
        .pair
        .drive_irq([8, 8], 350)
        .unwrap();
    for cut in 352..=358 {
        run(&mut grid, &mut one, cut);
        run(&mut legacy, &mut one, cut);
        assert_eq!(grid.machine.sys.slot.island.pair.irq_levels(), [0, 0]);
        assert_eq!(
            legacy.machine.sys.slot.island.pair.irq_levels(),
            if cut <= 357 { [0, 0] } else { [8, 8] }
        );
        assert_eq!(
            grid.inspect_32x().sh.map(|s| s.regs),
            legacy.inspect_32x().sh.map(|s| s.regs)
        );
    }
    let mut old_tools = legacy.file_tools(0).unwrap();
    let mut bytes = vec![0; old_tools.size_bound()];
    let n = legacy.save_file(&mut bytes, &mut old_tools).unwrap();
    legacy.load_file(&bytes[..n], &mut old_tools).unwrap();
    let mut new_tools = grid.file_tools(0).unwrap();
    assert!(
        grid.load_file(&bytes[..n], &mut new_tools).is_err(),
        "legacy never silently adopts the grid"
    );
}

#[test]
fn pwm_reprogramming_keeps_the_old_phase_until_delivery() {
    let mut sys = idle(1);
    for (addr, data) in [(0x4032, 3), (0x4030, 0x105)] {
        let req = CycleReq {
            master: 3,
            addr,
            data,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        sys.machine.sys.slot.island.pwm.access(&req, 0, None);
    }
    sys.machine.sys.slot.island.receiver.views[0]
        .pwm
        .adopt(sys.machine.sys.slot.island.pwm.programming(), 0);
    run(&mut sys, &mut Play, 350);
    let req = CycleReq {
        master: 3,
        addr: 0x4032,
        data: 8,
        size: Size::Word,
        kind: CycleKind::Write,
        ..CycleReq::default()
    };
    sys.machine.sys.slot.island.pwm.access(&req, 349, None);
    let mut c = Change::new(349, input::PWM, 0);
    c.pwm = Some(sys.machine.sys.slot.island.pwm.programming());
    sys.machine.sys.slot.island.receiver.push(c);
    assert_eq!(
        sys.machine.sys.slot.island.receiver.views[0]
            .pwm
            .audio_next(),
        Some(350)
    );
    run(&mut sys, &mut Play, 351);
    assert_eq!(
        sys.machine.sys.slot.island.receiver.views[0]
            .pwm
            .audio_next(),
        Some(392)
    );
    assert_eq!(sys.machine.sys.slot.island.pwm.audio_next(), Some(392));
}

#[test]
fn cached_device_continuations_clip_new_milestones_and_match_exact() {
    let make = |id| {
        let master = sh_writer(
            [
                (0, 0xffff_fe92, 1, Size::Byte),
                (0, 0x4000, 0x8000, Size::Word),
                (0, 0x4100, 1, Size::Word),
                (0, 0x4200, 0x7fff, Size::Word),
                (6, 0x0400_0002, 0x1234, Size::Word),
                (100, 0x0400_0004, 0x5678_9abc, Size::Long),
                (100, 0x4104, 3, Size::Word),
                (0, 0x4106, 0x100, Size::Word),
                (0, 0x4108, 0x4321, Size::Word),
                (100, 0x4032, 401, Size::Word),
                (0, 0x4030, 0x105, Size::Word),
                (0, 0x4034, 30, Size::Word),
                (0, 0x4036, 60, Size::Word),
            ]
            .into_iter(),
        );
        let mut slave = irq_writer(&[]).into_vec();
        slave[8..10].copy_from_slice(&0x001bu16.to_be_bytes());
        interrupt_machine_md(
            id,
            [master, slave.into_boxed_slice()],
            false,
            vec![0x70, 0, 0xc0, 0xfc, 0xff, 0xff, 0x60, 0xf8],
        )
    };
    let mut oracle = make(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut oracle, &mut trace, 25001);
    let mut cuts: Vec<_> = (19..25001).step_by(113).collect();
    cuts.extend(
        trace
            .obs
            .cycles
            .iter()
            .flat_map(|(_, e)| match e {
                Event::Cycle { effect, .. } => vec![effect.saturating_sub(1), *effect, effect + 1],
                _ => Vec::new(),
            })
            .filter(|c| *c > 0 && *c < 25001),
    );
    cuts.extend([349, 350, 351, 699, 700, 701, 25001]);
    cuts.sort_unstable();
    cuts.dedup();
    let (mut play, mut exact) = (make(2), make(3));
    let mut policy = CountPlay::default();
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    for cut in cuts {
        run(&mut play, &mut policy, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(
            hash(&mut play),
            hash(&mut exact),
            "local milestone cut {cut}"
        );
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    let paths = policy.0.borrow();
    assert!(paths.contains(&SchedulerPath::X32OwnerGrant));
    drop(paths);
    let mut continuous = make(4);
    let mut whole = CountPlay::default();
    run(&mut continuous, &mut whole, 25001);
    assert!(
        whole.0.borrow().contains(&SchedulerPath::X32OwnerReceipt),
        "continuous local device receipts"
    );
    assert_eq!(hash(&mut play), hash(&mut oracle));
    assert_eq!(hash(&mut continuous), hash(&mut oracle));
}

#[test]
fn extracted_receiver_kernel_returns_ordered_absolute_effects_once() {
    let mut system = idle(1);
    let x = &mut system.machine.sys.slot.island;
    for (kind, level) in [(input::RESET, 0), (input::RESET, 1), (input::DREQ, 1)] {
        x.receiver.push(Change::new(349, kind, level));
    }
    assert!(input::deliver(&mut x.receiver, &mut x.fifo, 349, 0).is_none());
    let delivery = input::deliver(&mut x.receiver, &mut x.fifo, 350, 0).unwrap();
    let pins: Vec<_> = delivery.pins().collect();
    assert!(matches!(
        pins.as_slice(),
        [
            input::Pin::Reset(false),
            input::Pin::Reset(true),
            input::Pin::Dreq(top_bus::DreqChannel::Dreq0, false, 3)
        ]
    ));
    assert!(input::deliver(&mut x.receiver, &mut x.fifo, 350, 0).is_none());
}

#[test]
fn md_fifo_publish_then_local_pop_does_not_restore_stale_dreq() {
    let mut system = idle(1);
    let x = &mut system.machine.sys.slot.island;
    let mut map = system.machine.sys.slot.link.map;
    let mut effect = |master, addr, data, at, kind| {
        crate::x32::devices::access::<true>(
            &mut crate::x32::devices::State {
                video: &mut x.video,
                pwm: &mut x.pwm,
                fifo: &mut x.fifo,
                receiver: &mut x.receiver,
            },
            &mut map,
            &CycleReq {
                master,
                addr,
                data,
                size: Size::Word,
                kind,
                ..CycleReq::default()
            },
            at,
            None,
        );
    };
    effect(0, 0x00a1_5110, 8, 0, CycleKind::Write);
    effect(0, 0x00a1_5106, 4, 1, CycleKind::Write);
    for i in 0..4 {
        effect(0, 0x00a1_5112, i, 2 + u64::from(i), CycleKind::Write);
    }
    let at = x.fifo.deadline().unwrap();
    input::deliver(&mut x.receiver, &mut x.fifo, at, 0);
    assert_eq!(x.receiver.deadline(), 350);
    for at in [20, 40, 60, 80] {
        crate::x32::devices::access::<true>(
            &mut crate::x32::devices::State {
                video: &mut x.video,
                pwm: &mut x.pwm,
                fifo: &mut x.fifo,
                receiver: &mut x.receiver,
            },
            &mut map,
            &CycleReq {
                master: 3,
                addr: 0x4012,
                size: Size::Word,
                kind: CycleKind::Read,
                ..CycleReq::default()
            },
            at,
            None,
        );
        if let Some(at) = x.fifo.deadline() {
            input::deliver(&mut x.receiver, &mut x.fifo, at, 0);
        }
    }
    let level = x.fifo.level();
    assert!(!level, "the block was drained within the interval");
    let delivery = input::deliver(&mut x.receiver, &mut x.fifo, 350, 0).unwrap();
    assert!(delivery.pins().any(
        |pin| matches!(pin, input::Pin::Dreq(top_bus::DreqChannel::Dreq0, v, _) if v == level)
    ));
}

#[test]
fn queued_programming_cannot_undo_newer_local_programming() {
    let mut system = idle(1);
    let x = &mut system.machine.sys.slot.island;
    let mut map = system.machine.sys.slot.link.map;
    map.irq.fm = true;
    x.receiver.ownership_write(0, true, 0);
    input::deliver(&mut x.receiver, &mut x.fifo, 350, 0);
    for (master, addr, data, at) in [
        (4, 0x4032, 101, 360),
        (4, 0x4100, 1, 361),
        (3, 0x4032, 201, 380),
        (3, 0x4100, 2, 381),
    ] {
        crate::x32::devices::access::<true>(
            &mut crate::x32::devices::State {
                video: &mut x.video,
                pwm: &mut x.pwm,
                fifo: &mut x.fifo,
                receiver: &mut x.receiver,
            },
            &mut map,
            &CycleReq {
                master,
                addr,
                data,
                size: Size::Word,
                kind: CycleKind::Write,
                ..CycleReq::default()
            },
            at,
            None,
        );
    }
    assert_eq!(x.receiver.deadline(), 700, "peer delivery remains queued");
    assert!(x.receiver.views[0].pwm.programming() == x.pwm.programming());
    assert!(x.receiver.views[0].raster == x.video.irq_raster());
    input::deliver(&mut x.receiver, &mut x.fifo, 700, 0);
    assert!(
        x.receiver
            .views
            .iter()
            .all(|v| v.pwm.programming() == x.pwm.programming()),
        "older PWM snapshot undid local programming"
    );
    assert!(
        x.receiver
            .views
            .iter()
            .all(|v| v.raster == x.video.irq_raster()),
        "older raster snapshot undid local programming"
    );
    assert_eq!(x.receiver.deadline(), u64::MAX);
}

#[test]
fn local_handler_clear_and_short_rte_do_not_reenter() {
    let mut boot = vec![0; 512];
    boot[..8].copy_from_slice(&[0, 0, 0, 8, 6, 3, 0xf0, 0]);
    let words: [u16; 8] = [
        0xd105, 0xe001, 0x2101, 0xe000, 0x400e, 0xaffe, 0x0009, 0x0009,
    ];
    for (i, w) in words.iter().enumerate() {
        boot[8 + 2 * i..10 + 2 * i].copy_from_slice(&w.to_be_bytes());
    }
    boot[32..36].copy_from_slice(&0x2000_4000u32.to_be_bytes());
    boot[67 * 4..68 * 4].copy_from_slice(&0x180u32.to_be_bytes());
    for (i, w) in [0xe000u16, 0xd103, 0x2101, 0x002b, 0x0009, 0x0009]
        .iter()
        .enumerate()
    {
        boot[0x180 + 2 * i..0x182 + 2 * i].copy_from_slice(&w.to_be_bytes());
    }
    boot[0x190..0x194].copy_from_slice(&0x2000_401cu32.to_be_bytes());
    let make = |id| {
        let mut s = interrupt_machine(id, [boot.clone().into(), irq_writer(&[])], false);
        s.submit_irq(S32xIrq::Pwm, Time::md(2000)).unwrap();
        s
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut play, &mut Play, 10000);
    run(&mut exact, &mut trace, 10000);
    assert_eq!(hash(&mut play), hash(&mut exact));
    let clears: Vec<_> = trace
        .obs
        .cycles
        .iter()
        .filter_map(|(m, e)| match e {
            Event::Cycle {
                addr: 0x2000_401c,
                kind: CycleKind::Write,
                effect,
                ..
            } if *m == 3 => Some(*effect),
            _ => None,
        })
        .collect();
    assert_eq!(clears.len(), 1, "short RTE must not re-enter: {clears:?}");
    assert!(trace.obs.cycles.iter().any(|(m,e)| matches!(e,Event::Cycle {addr:0x184,kind:CycleKind::Fetch,effect,..} if *m==3 && effect.abs_diff(clears[0])<350)));
}

#[test]
fn input_queue_overflow_is_a_device_stop() {
    let mut system = idle(1);
    run(&mut system, &mut Play, 6);
    let x = &mut system.machine.sys.slot.island;
    for _ in 0..64 {
        x.receiver.command(0, 3);
    }
    let mut map = system.machine.sys.slot.link.map;
    for (addr, data, at) in [
        (0x00a1_5110, 8, 0),
        (0x00a1_5106, 4, 1),
        (0x00a1_5112, 1, 2),
        (0x00a1_5112, 2, 3),
        (0x00a1_5112, 3, 4),
        (0x00a1_5112, 4, 5),
    ] {
        crate::x32::devices::access::<true>(
            &mut crate::x32::devices::State {
                video: &mut x.video,
                pwm: &mut x.pwm,
                fifo: &mut x.fifo,
                receiver: &mut x.receiver,
            },
            &mut map,
            &CycleReq {
                master: 0,
                addr,
                data,
                size: Size::Word,
                kind: CycleKind::Write,
                ..CycleReq::default()
            },
            at,
            None,
        );
    }
    assert_eq!(x.fifo.deadline(), Some(7));
    let mut policy = Play;
    let mut execution = crate::exec::Execution::new(&mut policy, 8, S32x::table(TableKind::Fast));
    System::<S32x>::run_serial(&mut system.machine.sys, &mut execution, 6);
    assert!(matches!(
        execution.device_stop,
        Some(crate::DeviceStop {
            at: Time { edge: 7, .. },
            source: crate::md::VDP_FAULT_SOURCE,
            error: crate::RenderError::LegacySchedule,
        })
    ));
}
#[test]
fn receiver_sources_follow_queued_changes_on_the_same_tick() {
    let mut system = idle(1);
    let receiver = &mut system.machine.sys.slot.island.receiver;
    let mut clear = Change::new(349, input::ENCODER, 0);
    clear.req = Some(CycleReq {
        master: 3,
        addr: 0x401c,
        kind: CycleKind::Write,
        size: Size::Word,
        ..CycleReq::default()
    });
    receiver.push(clear);
    let delivery =
        input::deliver(receiver, &mut system.machine.sys.slot.island.fifo, 350, 1).unwrap();
    assert_eq!(delivery.levels, [6, 6]);
}

fn peer_fixture(id: u64) -> System<S32x> {
    let boot = core::array::from_fn(|chip| {
        let chip = u32::try_from(chip).unwrap();
        sh_writer(
            [
                (0, 0xffff_fe92, 1, Size::Byte),
                (
                    0,
                    0x4000,
                    if chip == 0 { 0x800f } else { 0x808f },
                    Size::Word,
                ),
                (0, 0x4004, if chip == 0 { 3 } else { 7 }, Size::Word),
                (0, 0x4032, if chip == 0 { 31 } else { 41 }, Size::Word),
                (0, 0x4030, 0x185, Size::Word),
                (0, 0x4100, 1, Size::Word),
                (0, 0x4200 + 2 * chip, 0x1234 + chip, Size::Word),
            ]
            .into_iter(),
        )
    });
    let mut writer = Vec::new();
    emit(&mut writer, &[0x4e72, 0x2700]);
    interrupt_machine_md(id, boot, false, writer)
}
#[test]
fn b3_dual_cached_sh_views_match_exact_and_rollback_at_every_tick() {
    let cuts: Vec<_> = (1..=1401).collect();
    let trace = interrupt_cuts(peer_fixture, &cuts, |_, _| {});
    for addr in [0x4000, 0x4004, 0x4032, 0x4030, 0x4100] {
        assert!(trace.cycles.iter().any(|(m,e)|matches!(e,Event::Cycle{addr:a,kind:CycleKind::Write,..} if *m>=3 && *a==addr)),"fixture did not reach {addr:x}");
    }
}
#[test]
fn b3_file_boundary_keeps_each_view_and_queued_handovers() {
    for cut in [349, 350, 351, 699, 700, 701, 1049, 1050, 1051] {
        let mut play = peer_fixture(1);
        run(&mut play, &mut Play, cut);
        let mut tools = play.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let n = play.save_file(&mut bytes, &mut tools).unwrap();
        let mut restored = peer_fixture(2);
        let mut tools = restored.file_tools(0).unwrap();
        restored.load_file(&bytes[..n], &mut tools).unwrap();
        assert_eq!(hash(&mut restored), hash(&mut play));
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        run(&mut play, &mut Play, 2001);
        run(&mut restored, &mut exact, 2001);
        assert_eq!(hash(&mut restored), hash(&mut play), "restore at {cut}");
    }
}
fn handover_fixture(id: u64) -> System<S32x> {
    let master = sh_writer(
        [
            (0, 0xffff_fe92, 1, Size::Byte),
            (0, 0x4000, 0x800f, Size::Word),
            (0, 0x4100, 1, Size::Word),
            (0, 0x4200, 0x7fff, Size::Word),
            (0, 0x0400_0000, 0x1234, Size::Word),
            (20, 0x0400_0002, 0x5678, Size::Word),
            (0, 0x4000, 15, Size::Word),
        ]
        .into_iter(),
    );
    let mut writer = Vec::new();
    for (addr, data) in [
        (0xc0_0004, 0x8104),
        (0xc0_0004, 0x8c81),
        (0xa1_5100, 0x8003),
        (0xa1_5100, 3),
        (0xa1_5180, 2),
        (0xa1_5200, 0x2345),
        (0x84_0000, 0x6789),
    ] {
        store(&mut writer, addr, data, true);
    }
    emit(&mut writer, &[0x703f, 0x51c8, 0xfffe]);
    store(&mut writer, 0xc0_0004, 0x8c00, true);
    emit(&mut writer, &[0x703f, 0x51c8, 0xfffe]);
    store(&mut writer, 0xc0_0004, 0x8c81, true);
    emit(&mut writer, &[0x4e72, 0x2700]);
    interrupt_machine_md(id, [master, irq_writer(&[])], false, writer)
}
#[test]
fn b3_live_md_handovers_and_raster_changes_match_exact_at_ties_cuts_and_reload() {
    let mut oracle = handover_fixture(1);
    let mut trace = Inspect::trace(RvWindowTrace::default(), TableKind::Exact);
    run(&mut oracle, &mut trace, 40001);
    let writes: Vec<_> = trace
        .obs
        .0
        .iter()
        .filter_map(|(m, e)| match e {
            Event::Cycle {
                addr,
                kind: CycleKind::Write,
                effect,
                ..
            } if (*m == 0 && matches!(addr, 0xa1_5100 | 0xc0_0004))
                || (*m >= 3 && *addr == 0x4000) =>
            {
                Some(*effect)
            }
            _ => None,
        })
        .collect();
    assert!(
        writes.len() >= 7,
        "fixture did not exercise the hand-over and timing writers: {writes:?}; MD samples {:?}; PC {:x}",
        trace
            .obs
            .0
            .iter()
            .filter_map(|(m, e)| match e {
                Event::Cycle { addr, effect, .. } if *m == 0 => Some((*addr, *effect)),
                _ => None,
            })
            .take(24)
            .collect::<Vec<_>>(),
        oracle.inspect_32x().main.au
    );
    let mut cuts: Vec<_> = (1..40001).step_by(349).collect();
    for w in writes {
        let b = input::boundary(w);
        cuts.extend([w, w + 1, w + 2, b - 1, b, b + 1]);
    }
    cuts.push(40001);
    cuts.sort_unstable();
    cuts.dedup();
    let mut saw_phase = false;
    let mut adoption = None;
    interrupt_cuts(handover_fixture, &cuts, |sys, cut| {
        if let Some((due, phase)) = adoption
            && cut == due + 1
        {
            assert!(
                sys.machine.sys.slot.island.video.raster_phase() == phase,
                "device phase not adopted exactly at the boundary"
            );
        }
        if cut % input::QUANTUM == 0 {
            let phase = sys.machine.sys.slot.island.receiver.phase();
            if phase != sys.machine.sys.slot.island.video.raster_phase() {
                saw_phase = true;
                adoption = Some((cut, phase));
            }
        }
    });
    assert!(
        saw_phase,
        "fixture did not retain an MD phase change until the boundary"
    );
}

#[test]
fn b3_exact_hint_pin_probe_records_the_first_contract_difference() {
    let mut writer = Vec::new();
    emit(&mut writer, &[0x4e72, 0x2700]);
    let mut sys = interrupt_machine_md(
        1,
        [
            sh_writer(core::iter::empty()),
            sh_writer(core::iter::empty()),
        ],
        false,
        writer,
    );
    for master in [3, 4] {
        let r = CycleReq {
            master,
            addr: 0x4000,
            data: 4,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        sys.machine.sys.slot.link.map.irq.access(&r, true);
        for view in &mut sys.machine.sys.slot.island.receiver.views {
            view.irq.access(&r, true);
        }
    }
    let reload = sys.inspect_32x().vdp.origin + 10260;
    let write = reload - 1;
    let clear = write - write % 7 - 3;
    let due = input::boundary(write);
    assert!(
        reload < due,
        "fixture must straddle the line edge inside a grid cell"
    );
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    run(&mut sys, &mut exact, clear + 1);
    for master in [3, 4] {
        let r = CycleReq {
            master,
            addr: 0x4018,
            data: 0,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        sys.machine.sys.slot.link.map.irq.access(&r, true);
        sys.machine
            .sys
            .slot
            .island
            .receiver
            .encoder_write(&r, true, clear);
        sys.machine
            .sys
            .slot
            .island
            .pair
            .deliver_irq(sys.machine.sys.slot.island.receiver.levels(), clear);
    }
    run(&mut sys, &mut exact, write + 1);
    let r = CycleReq {
        master: 3,
        addr: 0x4004,
        data: 7,
        size: Size::Word,
        kind: CycleKind::Write,
        ..CycleReq::default()
    };
    sys.machine.sys.slot.link.map.irq.access(&r, true);
    sys.machine
        .sys
        .slot
        .island
        .receiver
        .encoder_write(&r, true, write);
    let source = reload + 7680;
    let sample = (source / 7 + 1) * 7;
    let mut cuts = vec![reload + 1, due, due + 1];
    cuts.extend(source - 6..=sample + 4);
    for cut in cuts {
        run(&mut sys, &mut exact, cut);
        let levels = sys.machine.sys.slot.island.pair.irq_levels();
        let retired = sys.machine.sys.slot.island.pair.benchmark_retirements();
        let read = CycleReq {
            master: 3,
            addr: 0x4004,
            size: Size::Word,
            kind: CycleKind::Read,
            ..CycleReq::default()
        };
        let data = sys.machine.sys.slot.link.map.irq.access(&read, true).0;
        std::println!(
            "PIN {cut} {} {} {} {} {data}",
            levels[0],
            levels[1],
            retired[0],
            retired[1]
        );
        assert_eq!(levels, if cut <= sample { [0, 0] } else { [0, 10] });
        assert_eq!(data, 7);
    }
}

#[test]
#[ignore = "B1: requires the equalized cell driver; B0 loop is disabled"]
fn play_lead_video_and_peer_generators_match_exact_across_cells() {
    let mut play = peer_fixture(1);
    let mut exact = peer_fixture(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for cut in [
        1, 349, 350, 351, 601, 699, 700, 701, 1049, 1050, 1051, 1401, 3001, 7777, 8401, 12001,
    ] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut reference, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "video lead cut {cut}");
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    let mut continuous = peer_fixture(3);
    run(&mut continuous, &mut Play, 12001);
    assert_eq!(
        hash(&mut continuous),
        hash(&mut exact),
        "uninterrupted video lead"
    );
}

#[test]
#[ignore = "B1: requires the equalized cell driver; B0 loop is disabled"]
fn play_lead_long_vdp_retires_each_half_before_the_next_grant() {
    fn fixture(id: u64) -> System<S32x> {
        let boot = core::array::from_fn(|chip| {
            sh_writer(
                [
                    (0, 0xffff_fe92, 1, Size::Byte),
                    (0, 0x4100, 0x0001_0001, Size::Long),
                    (0, 0x4100, 0x0001_0000, Size::Long),
                    (
                        0,
                        0x4200 + 2 * u32::try_from(chip).unwrap(),
                        0x1234,
                        Size::Word,
                    ),
                ]
                .into_iter(),
            )
        });
        let mut writer = Vec::new();
        emit(&mut writer, &[0x4e72, 0x2700]);
        interrupt_machine_md(id, boot, false, writer)
    }
    let mut play = fixture(1);
    let mut exact = fixture(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for cut in 1..=2001 {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut reference, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "long VDP cut {cut}");
    }
    let mut continuous = fixture(3);
    run(&mut continuous, &mut Play, 2001);
    assert_eq!(
        hash(&mut continuous),
        hash(&mut exact),
        "long VDP uninterrupted"
    );
    assert!(continuous.machine.sys.slot.island.video.regs.half.is_none());
}
