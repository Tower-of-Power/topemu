// SPDX-License-Identifier: MPL-2.0
//! Adopted contract B/3, not measured silicon latency.
use super::*;
use crate::x32::{devices, dreq};
use top_bus::{CycleKind, SampleAt, Size, Timing, Transaction};

struct Board {
    receiver: Receiver,
    video: video::Video,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    map: map::Map,
}
impl Board {
    fn new(sh_owner: bool) -> Self {
        let video = video::Video::new(true);
        let mut map = map::Map::POWER;
        map.irq.fm = sh_owner;
        let mut receiver = Receiver::new(map.irq, video.irq_raster(), video.raster_phase());
        receiver.ownership = [sh_owner; 3];
        Self {
            receiver,
            video,
            pwm: pwm::Pwm::POWER,
            fifo: dreq::Fifo::POWER,
            map,
        }
    }
    fn effect(&mut self, req: CycleReq, at: u64) -> u32 {
        if issuer(req.master).is_some() && map::Encoder::register(&req) {
            let data = self.map.irq.access(&req, true).0;
            self.receiver.encoder_write(&req, true, at);
            data
        } else if req.addr == 0xa1_5100 {
            self.map.irq.fm = req.data & 0x8000 != 0;
            self.receiver
                .ownership_write(req.master, self.map.irq.fm, at);
            req.data
        } else {
            devices::access::<true>(
                &mut devices::State {
                    video: &mut self.video,
                    pwm: &mut self.pwm,
                    fifo: &mut self.fifo,
                    receiver: &mut self.receiver,
                },
                &mut self.map,
                &req,
                at,
                None,
            )
            .data
        }
    }
    fn deliver(&mut self, at: u64) -> Option<Delivery> {
        let delivery = deliver(&mut self.receiver, &mut self.fifo, at, 0);
        if let Some(phase) = delivery.as_ref().and_then(|d| d.phase) {
            self.video.capture_until(at);
            self.video.adopt_phase(phase);
        }
        delivery
    }
}
fn req(master: u8, addr: u32, data: u32) -> CycleReq {
    CycleReq {
        master,
        addr,
        data,
        size: Size::Word,
        kind: CycleKind::Write,
        ..CycleReq::default()
    }
}
fn changed(view: View, baseline: View, addr: u32) -> bool {
    match addr {
        0x4000 => view.irq.inspect().hen != baseline.irq.inspect().hen,
        0x4004 => view.irq.inspect().h_interval != baseline.irq.inspect().h_interval,
        0x4030 | 0x4032 => view.pwm.programming() != baseline.pwm.programming(),
        0x4100 => view.raster != baseline.raster,
        _ => unreachable!(),
    }
}
#[test]
fn every_peer_programming_cause_sweeps_boundary_and_dmac_issuer() {
    for (addr, data) in [
        (0x4000, 0x8080),
        (0x4004, 7),
        (0x4030, 0x185),
        (0x4032, 11),
        (0x4100, 0x41),
    ] {
        for master in 3..=6 {
            for write in [349, 350, 351, 699, 700, 701] {
                let mut b = Board::new(true);
                let own = issuer(master).unwrap();
                let peer = own ^ 1;
                let old = b.receiver.views[peer];
                b.effect(req(master, addr, data), write);
                assert!(changed(b.receiver.views[own], old, addr), "self at effect");
                assert!(
                    !changed(b.receiver.views[peer], old, addr),
                    "peer before grid"
                );
                let due = if write < 350 {
                    350
                } else if write < 700 {
                    700
                } else {
                    1050
                };
                b.deliver(due - 1);
                assert!(!changed(b.receiver.views[peer], old, addr));
                assert!(
                    b.receiver
                        .snapshot()
                        .valid(due, b.video.raster_phase(), b.map.irq.fm)
                );
                let mut restored = Receiver::from_state(&b.receiver.snapshot());
                b.deliver(due);
                let mut fifo = dreq::Fifo::POWER;
                deliver(&mut restored, &mut fifo, due, 0);
                assert!(changed(b.receiver.views[peer], old, addr));
                assert!(changed(restored.views[peer], old, addr));
                assert_eq!(b.receiver.deadline(), u64::MAX);
            }
        }
    }
}
#[test]
fn immediate_programming_supersedes_only_its_view_and_kind() {
    let mut b = Board::new(true);
    b.effect(req(3, 0x4004, 3), 20);
    b.effect(req(3, 0x4000, 0x8080), 21);
    b.effect(req(4, 0x4004, 7), 30);
    assert_eq!(b.receiver.views[0].irq.inspect().h_interval, 3);
    assert_eq!(b.receiver.views[1].irq.inspect().h_interval, 7);
    assert!(!b.receiver.views[1].irq.inspect().hen);
    b.deliver(350);
    assert_eq!(
        b.receiver.views.map(|v| v.irq.inspect().h_interval),
        [7, 7],
        "older interval undid local programming"
    );
    assert!(b.receiver.views.iter().all(|v| v.irq.inspect().hen));
}
#[test]
fn masks_and_clears_stay_local_while_shared_programming_waits() {
    let mut b = Board::new(true);
    b.effect(req(3, 0x4000, 0x800f), 10);
    b.effect(req(4, 0x4000, 0x800f), 11);
    b.receiver.raise(8);
    assert_eq!(b.receiver.levels(), [12, 12]);
    b.effect(req(3, 0x4016, 0), 12);
    assert_eq!(b.receiver.levels(), [0, 12]);
    b.deliver(350);
    assert_eq!(b.receiver.levels(), [0, 12]);
}
#[test]
fn all_fm_writers_follow_gain_and_relinquish_table_at_each_cut() {
    for before in [false, true] {
        for fm in [false, true] {
            for master in [0, 1, 3, 4, 5, 6] {
                for write in [349, 350, 351] {
                    let mut b = Board::new(before);
                    let writer = party(master);
                    let addr = if issuer(master).is_some() {
                        0x4000
                    } else {
                        0xa1_5100
                    };
                    b.effect(req(master, addr, if fm { 0x8000 } else { 0 }), write);
                    assert_eq!(b.map.irq.fm, fm, "readback is exact");
                    for p in 0..3 {
                        let expected = if p == writer && (p != 0) != fm {
                            fm
                        } else {
                            before
                        };
                        assert_eq!(
                            b.receiver.ownership[p], expected,
                            "authorization view changed inside the cell"
                        );
                    }
                    let due = if write < 350 {
                        350
                    } else if write < 700 {
                        700
                    } else {
                        1050
                    };
                    b.deliver(due - 1);
                    assert!(
                        b.receiver
                            .snapshot()
                            .valid(due, b.video.raster_phase(), b.map.irq.fm),
                        "pending ownership invalid at exclusive grid cut"
                    );
                    let mut restored = Receiver::from_state(&b.receiver.snapshot());
                    b.deliver(due);
                    let mut fifo = dreq::Fifo::POWER;
                    deliver(&mut restored, &mut fifo, due, 0);
                    assert!(b.receiver.ownership.iter().all(|v| *v == fm));
                    assert!(restored.ownership.iter().all(|v| *v == fm));
                }
            }
        }
    }
}
#[test]
fn fm_order_in_one_cell_and_same_edge_is_bus_effect_order() {
    for second in [349, 340] {
        let mut b = Board::new(false);
        b.effect(req(0, 0xa1_5100, 0x8000), 300);
        b.effect(req(0, 0xa1_5100, 0), second);
        assert!(b.receiver.fm(&req(0, 0, 0)), "MD relinquished until grid");
        assert_eq!(b.receiver.gain(&req(0, 0, 0)), Some(350));
        assert_eq!(
            b.receiver.gain(&req(3, 0, 0)),
            None,
            "final queued owner decides hold"
        );
        b.deliver(350);
        assert!(!b.receiver.fm(&req(0, 0, 0)));
    }
    let mut b = Board::new(false);
    for fm in [true, false, true] {
        b.effect(req(0, 0xa1_5100, if fm { 0x8000 } else { 0 }), 349);
    }
    b.deliver(350);
    assert!(b.receiver.fm(&req(3, 0, 0)));
}
fn open_video(master: u8, addr: u32) -> Transaction {
    let r = req(master, addr, 0x1234);
    let mut record = Transaction::posted(r);
    assert!(record.grant(
        video::storage(addr, issuer(master).is_some()).unwrap() as u16,
        Timing {
            grant: 100,
            effect: None,
            end: None,
            sample: SampleAt::None
        },
        1
    ));
    record
}
#[test]
fn gaining_sh_video_stays_open_across_boundary_cut_then_becomes_ready() {
    let mut b = Board::new(false);
    b.effect(req(0, 0xa1_5100, 0x8000), 300);
    let mut record = open_video(3, 0x4200);
    assert_eq!(
        devices::sh_ready::<true>(&b.video, &record, b.map.irq.fm, &b.receiver, 349),
        350,
        "gaining SH access did not hold until adoption"
    );
    assert_eq!(record.timing().end, None);
    let restored = Receiver::from_state(&b.receiver.snapshot());
    b.deliver(350);
    assert_eq!(restored.deadline(), 350, "cut retains hand-over");
    assert_eq!(
        devices::sh_ready::<true>(&b.video, &record, b.map.irq.fm, &b.receiver, 350),
        356
    );
    let service = devices::advance::<true, true, _>(
        &mut devices::State {
            video: &mut b.video,
            pwm: &mut b.pwm,
            fifo: &mut b.fifo,
            receiver: &mut b.receiver,
        },
        &mut b.map,
        &mut record,
        356,
        true,
        |_, _| (),
    );
    assert_eq!(service.resolved, Some((*record.req(), 357)));
    assert_eq!(
        record.timing().end.unwrap() % u64::from(top_time::SH2_TICKS),
        0
    );
    assert_eq!(b.effect(req(3, 0x4200, 0x1234), 350), 0x1234);
    let read = CycleReq {
        kind: CycleKind::Read,
        ..req(4, 0x4200, 0)
    };
    assert_eq!(
        b.effect(read, 350),
        0x1234,
        "both SHs see exact device data"
    );
}
#[test]
fn non_owner_without_pending_gain_keeps_ignored_write() {
    let mut b = Board::new(false);
    b.effect(req(3, 0x0400_0000, 0x1234), 100);
    assert_eq!(b.video.pages[1].bytes()[0..2], [0, 0]);
    assert_eq!(b.receiver.gain(&req(3, 0, 0)), None);
}
#[test]
fn raster_origin_and_mode_have_independent_supersession() {
    for write in [349, 350, 351] {
        let mut b = Board::new(true);
        let old = b.video.raster_phase();
        let next = old.rephase(write, Some((1, 313 * 10260, true)), 313);
        b.receiver.phase_write(write, next);
        b.effect(req(3, 0x4100, 0x41), write);
        assert!(b.video.raster_phase() == old);
        assert!(b.receiver.views[0].raster != b.receiver.views[1].raster);
        let due = if write < 350 {
            350
        } else if write < 700 {
            700
        } else {
            1050
        };
        b.deliver(due - 1);
        assert!(b.video.raster_phase() == old);
        b.deliver(due);
        assert!(
            b.video.raster_phase() == next,
            "adopted phase was reanchored"
        );
        assert!(
            b.receiver
                .views
                .iter()
                .all(|v| v.raster == b.video.irq_raster())
        );
        assert_eq!(b.receiver.deadline(), u64::MAX);
        b.receiver.phase_write(due + 1, next);
        assert_eq!(
            b.receiver.deadline(),
            u64::MAX,
            "unchanged phase queues nothing"
        );
    }
}
#[test]
fn md_pwm_changes_wait_in_both_views_and_local_audio_data_is_exact() {
    let mut b = Board::new(false);
    let old = b.receiver.views[0].pwm.programming();
    b.effect(req(0, 0xa1_5132, 11), 349);
    assert!(b.receiver.views.iter().all(|v| v.pwm.programming() == old));
    assert_eq!(b.pwm.inspect(None).cycle, 11);
    b.deliver(350);
    assert!(
        b.receiver
            .views
            .iter()
            .all(|v| v.pwm.programming() == b.pwm.programming())
    );
}

fn apply_dreq(delivery: Option<Delivery>, levels: &mut [bool; 2]) {
    if let Some(delivery) = delivery {
        for pin in delivery.pins() {
            if let Pin::Dreq(top_bus::DreqChannel::Dreq0, level, targets) = pin {
                for (chip, value) in levels.iter_mut().enumerate() {
                    if targets & (1 << chip) != 0 {
                        *value = level;
                    }
                }
            }
        }
    }
}
fn fifo_case(master: u8) {
    let mut b = Board::new(false);
    for (addr, data) in [
        (0xa1_5110, 4),
        (0xa1_5106, 4),
        (0xa1_5112, 0),
        (0xa1_5112, 1),
        (0xa1_5112, 2),
        (0xa1_5112, 3),
    ] {
        b.fifo.access(&req(0, addr, data), &mut b.map.rv, 0);
    }
    let mut levels = [false; 2];
    apply_dreq(b.deliver(7), &mut levels);
    assert_eq!(levels, [true; 2]);
    let own = issuer(master).unwrap();
    let peer = own ^ 1;
    for (n, at) in [8, 22, 36, 50].into_iter().enumerate() {
        let read = CycleReq {
            kind: CycleKind::Read,
            ..req(master, 0x4012, 0)
        };
        assert_eq!(
            b.effect(read, at),
            u32::try_from(n).unwrap(),
            "FIFO data is exact"
        );
        apply_dreq(b.deliver(at + 6), &mut levels);
        assert!(!levels[own], "issuer sees its low gap");
        assert!(
            levels[peer],
            "FIFO pop reached the other SH before the grid"
        );
        if n < 3 {
            apply_dreq(b.deliver(at + 13), &mut levels);
        }
    }
    assert!(!b.fifo.level());
    assert!(
        b.receiver
            .snapshot()
            .valid(350, b.video.raster_phase(), b.map.irq.fm)
    );
    let delivery = b.deliver(350);
    assert!(
        delivery
            .as_ref()
            .unwrap()
            .pins()
            .all(|pin| !matches!(pin, Pin::Dreq(top_bus::DreqChannel::Dreq0, true, _))),
        "obsolete FIFO high replayed at the boundary"
    );
    apply_dreq(delivery, &mut levels);
    assert_eq!(
        levels, [false; 2],
        "delivery samples current level, not obsolete high"
    );
}
#[test]
fn fifo_pops_delay_only_the_other_chip_and_never_replay_obsolete_high() {
    for master in 3..=6 {
        fifo_case(master);
    }
}

#[test]
fn hint_reload_uses_each_views_programming_at_the_actual_line_edge() {
    let mut b = Board::new(true);
    for view in &mut b.receiver.views {
        for master in [3, 4] {
            view.irq.access(&req(master, 0x4000, 4), true);
        }
    }
    b.effect(req(3, 0x4004, 7), 10259);
    b.deliver(10260); // issuer reloads; peer's programming is still the old interval
    assert_eq!(
        b.receiver.views.map(|v| v.irq.inspect().h_remaining),
        [7, 0]
    );
    b.deliver(10500); // peer adopts without retroactively reloading the previous edge
    b.deliver(17940);
    assert_eq!(b.receiver.levels(), [0, 10]);
}
#[test]
fn pwm_edges_follow_each_views_programming_without_retroactive_irq() {
    for master in [3, 4] {
        let mut b = Board::new(true);
        for view in &mut b.receiver.views {
            for master in [3, 4] {
                view.irq.access(&req(master, 0x4000, 1), true);
            }
        }
        b.pwm.access(&req(3, 0x4032, 101), 0, None);
        b.pwm.access(&req(3, 0x4030, 0x185), 0, None);
        for view in &mut b.receiver.views {
            view.pwm.adopt(b.pwm.programming(), 0);
        }
        b.effect(req(master, 0x4032, 3), 350);
        let mut before = [0, 0];
        before[issuer(master).unwrap()] = 6;
        for at in 351..700 {
            b.deliver(at);
            if at == 365 {
                assert_eq!(
                    b.receiver.levels(),
                    before,
                    "PWM view missed its programmed edge"
                );
            }
        }
        assert_eq!(
            b.receiver.levels(),
            before,
            "PWM view missed its programmed edge"
        );
        b.deliver(700);
        assert_eq!(b.receiver.levels(), [6, 6]);
        assert!(
            b.receiver
                .snapshot()
                .valid(701, b.video.raster_phase(), b.map.irq.fm)
        );
    }
}

#[test]
fn gaining_md_video_waits_for_grid_and_is_ready_after_queued_adoption() {
    let (md, _) = crate::MdMachine::build(
        crate::Board::EARLY_NTSC,
        crate::cartridge::Image::from_raw(alloc::vec![0;512].into()),
        alloc::boxed::Box::default(),
        &[],
        crate::MdOptions::default(),
    )
    .unwrap();
    let mut b = Board::new(true);
    b.effect(req(3, 0x4000, 0), 300);
    let record = open_video(0, 0xa1_5200);
    let ready = |b: &Board, at| {
        crate::x32::Serial::<true, false>::md_video_ready(
            &md,
            &b.video,
            &record,
            b.map.irq.fm,
            &b.receiver,
            at,
        )
    };
    assert_eq!(ready(&b, 349), 350);
    assert_eq!(record.timing().end, None);
    b.deliver(350);
    assert_eq!(ready(&b, 350), 356);
    assert_eq!((ready(&b, 350) + 1) % u64::from(top_time::M68000_TICKS), 0);
}
#[test]
fn raw_fm_cannot_authorize_an_early_access_or_revoke_the_peer_early() {
    let mut b = Board::new(false);
    b.effect(req(0, 0xa1_5100, 0x8000), 349);
    b.effect(req(3, 0x4200, 0x1234), 349);
    assert_eq!(
        b.video.cram.bytes()[..2],
        [0, 0],
        "raw FM authorized an early access"
    );
    b.deliver(350);
    b.effect(req(3, 0x4000, 0), 351);
    b.effect(req(4, 0x4200, 0x5678), 352);
    assert_eq!(
        b.video.cram.bytes()[..2],
        [0x56, 0x78],
        "raw FM revoked the peer early"
    );
}
#[test]
fn slave_raster_view_can_bound_the_receiver_before_the_master_view() {
    let mut b = Board::new(true);
    for view in &mut b.receiver.views {
        for master in [3, 4] {
            view.irq.access(&req(master, 0x4000, 8), true);
        }
    }
    let edge = 239 * 10260 + 8352;
    b.effect(req(4, 0x4100, 0x41), edge - 1);
    assert_eq!(
        b.receiver.raster_edge(edge),
        edge,
        "slave raster deadline omitted"
    );
    b.deliver(edge);
    assert_eq!(b.receiver.levels(), [0, 12]);
}

#[test]
fn device_advance_keeps_drain_readiness_first_word_and_fill_in_order() {
    let mut b = Board::new(true);
    b.video.access(&req(3, 0x0400_0000, 0x1111), true, 0);
    b.video.access(&req(3, 0x0400_0002, 0x2222), true, 0);
    b.video.access(&req(3, 0x4108, 0xaaaa), true, 0); // seed fill and buffered drain due at 70
    b.video.drain(); // first buffered word at 35; second remains due at 70
    assert_eq!(b.video.fill_edge(), 70);
    let r = CycleReq {
        size: Size::Long,
        kind: CycleKind::Read,
        ..req(3, 0x4106, 0)
    };
    let mut record = Transaction::posted(r);
    assert!(record.grant(
        crate::Storage::X32VdpRegisters as u16,
        Timing {
            grant: 21,
            effect: None,
            end: None,
            sample: SampleAt::None
        },
        1
    ));
    let service = devices::advance::<true, true, _>(
        &mut devices::State {
            video: &mut b.video,
            pwm: &mut b.pwm,
            fifo: &mut b.fifo,
            receiver: &mut b.receiver,
        },
        &mut b.map,
        &mut record,
        70,
        true,
        |video, _| {
            assert_eq!(
                video.pages[1].bytes()[2..4],
                [0x22, 0x22],
                "MD readiness preceded buffered drain"
            );
            assert!(
                video.fill_pending(),
                "MD readiness ran after fill completion"
            );
        },
    );
    assert_eq!(service.ready, 70);
    assert_eq!(
        service.first.unwrap().effect.data,
        0,
        "SH first word ran after fill completion"
    );
    assert!(!b.video.fill_pending());
    assert_eq!(b.video.pages[1].bytes()[..4], [0xaa, 0xaa, 0x22, 0x22]);
}

#[test]
fn a_gain_cancelled_before_readiness_does_not_hold_the_access() {
    let mut b = Board::new(false);
    let record = open_video(3, 0x4200);
    b.effect(req(0, 0xa1_5100, 0x8000), 110);
    b.effect(req(0, 0xa1_5100, 0), 120);
    assert_eq!(
        b.receiver.gain(record.req()),
        None,
        "cancelled gain still held access"
    );
    assert_eq!(
        devices::sh_ready::<true>(&b.video, &record, false, &b.receiver, 148),
        153,
        "cancelled gain changed native readiness"
    );
    let read = CycleReq {
        kind: CycleKind::Read,
        ..*record.req()
    };
    assert_eq!(b.effect(read, 149), 0, "cancelled gain authorized the read");
}

#[test]
fn a_gain_queued_after_select_is_seen_at_readiness() {
    let mut b = Board::new(false);
    let record = open_video(3, 0x4200);
    assert_eq!(b.receiver.gain(record.req()), None);
    b.effect(req(0, 0xa1_5100, 0x8000), 120);
    assert_eq!(
        devices::sh_ready::<true>(&b.video, &record, false, &b.receiver, 148),
        350,
        "in-flight access missed the newly queued gain"
    );
    b.deliver(350);
    assert_eq!(
        devices::sh_ready::<true>(&b.video, &record, true, &b.receiver, 350),
        356,
        "gain did not resume on the native readiness edge"
    );
}

#[test]
fn forged_receiver_snapshots_reject_cross_device_and_target_mismatches() {
    let mut b = Board::new(false);
    let valid = |state: State, b: &Board| state.valid(350, b.video.raster_phase(), b.map.irq.fm);
    assert!(valid(b.receiver.snapshot(), &b));
    let mut forged = b.receiver.snapshot();
    forged.phase = forged.phase.rephase(349, Some((1, 313 * 10260, true)), 313);
    assert!(
        !valid(forged, &b),
        "unqueued device phase mismatch accepted"
    );
    let mut forged = b.receiver.snapshot();
    forged.ownership[0] = true;
    assert!(!valid(forged, &b), "unqueued FM mismatch accepted");
    for kind in [COMMAND, RESET, OWNERSHIP, PHASE] {
        let mut c = Change::new(349, kind, 0);
        if kind == PHASE {
            c.phase = Some(b.video.raster_phase());
        }
        b.receiver.push(c);
        let state = b.receiver.snapshot();
        assert!(valid(state, &b));
        for targets in [1, 2] {
            let mut forged = state;
            forged.pending[usize::from(forged.len) - 1]
                .as_mut()
                .unwrap()
                .targets = targets;
            assert!(!valid(forged, &b), "global cause accepted one-SH target");
        }
    }
    for (kind, addr) in [(ENCODER, 0x4000), (INTERVAL, 0x4004)] {
        let mut state = b.receiver.snapshot();
        let mut c = Change::new(349, kind, 0);
        c.req = Some(req(3, addr, 0));
        c.targets = 2;
        state.pending = [None; CAPACITY];
        state.pending[0] = Some(c);
        state.len = 1;
        assert!(valid(state, &b));
        for target in [1, 3] {
            let mut bad = state;
            bad.pending[0].as_mut().unwrap().targets = target;
            assert!(!valid(bad, &b), "encoder cause accepted wrong recipient");
        }
        let mut bad = state;
        bad.pending[0].as_mut().unwrap().req.as_mut().unwrap().addr = addr ^ 4;
        assert!(!valid(bad, &b), "encoder cause accepted wrong register");
    }
}

#[test]
fn derived_calendar_tracks_divergence_convergence_and_cold_restore() {
    let mut b = Board::new(true);
    b.receiver.raster_edge(20000);
    assert_eq!(
        b.receiver.raster_edge(1),
        b.receiver.views[0].raster.edge(1),
        "calendar reused a future query for an earlier cursor"
    );
    assert!(b.receiver.calendar().pwm_same && b.receiver.calendar().raster_same);
    b.effect(req(3, 0x4032, 11), 349);
    assert!(
        !b.receiver.calendar().pwm_same,
        "local PWM change kept shared calendar"
    );
    b.deliver(350);
    assert!(
        b.receiver.calendar().pwm_same,
        "PWM views did not converge at adoption"
    );
    let state = b.receiver.snapshot();
    let restored = Receiver::from_state(&state);
    assert!(restored.calendar.get().is_none());
    assert_eq!(restored.pwm_deadline(), b.receiver.pwm_deadline());
    assert_eq!(restored.raster_edge(351), b.receiver.raster_edge(351));
}
