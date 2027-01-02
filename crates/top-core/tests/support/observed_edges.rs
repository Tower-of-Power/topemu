// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{Board, Play, System};
use alloc::{boxed::Box, vec::Vec};
use core::{cell::RefCell, num::NonZeroU64};

#[derive(Clone, Copy)]
pub(in crate::md) struct Capture<'a>(
    pub(in crate::md) &'a RefCell<Vec<obs::ObservationFact>>,
    pub(in crate::md) obs::Cause,
);
impl Hooks for Capture<'_> {
    type Guard = ();
    const OBSERVED: bool = true;
    fn cause(self) -> obs::Cause {
        self.1
    }
    fn fact(self, fact: obs::ObservationFact) {
        self.0.borrow_mut().push(fact);
    }
    fn scope(self, _: Stage) {}
}

#[test]
fn bank_changes_after_grant_do_not_reinterpret_an_outstanding_beat() {
    let mut board = BoardState::new(
        Board::EARLY_NTSC,
        Box::default(),
        Box::default(),
        &super::super::chips::RECEIVERS,
    );
    let req = CycleReq {
        master: SOUND,
        addr: 0x8002,
        kind: CycleKind::Write,
        ..CycleReq::default()
    };
    board.state.seed_bank(0x180);
    let route = board.route(&req);
    board.state.set_route(1, route);
    board.state.seed_bank(0x1ff);
    assert_ne!(board.route(&req), board.state.route(1));
    let timing = Timing {
        grant: 15,
        effect: Some(90),
        end: Some(135),
        sample: SampleAt::At(90),
    };
    let obs::Cause::Bus { beat, .. } =
        bus_cause(&req, board.state.route(1), timing, CycleStatus::Ok, false)
    else {
        unreachable!()
    };
    assert_eq!(
        (beat.bank, beat.route, beat.request.addr),
        (Some(0x180), 0xc0_0002, 0x8002)
    );
}

#[test]
fn z80_pulse_release_and_acknowledged_ipl_fall_share_the_dot() {
    let mut rom = alloc::vec![0; 0x104];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom[0x100..].copy_from_slice(&[0x4e, 0x72, 0x27, 0x00]); // STOP, mask 7
    let mut system =
        System::power_on(Board::EARLY_NTSC, rom.into(), Box::new([]), NonZeroU64::MIN).unwrap();
    let chips = &mut system.machine.sys.chips;
    chips.console.vdp.write_control(0x8124);
    chips.console.vdp.write_control(0x8010);
    let at = 2_306_220;
    assert_eq!(
        system.run_until(&mut Play, Time::md(at), &mut system.slot()),
        crate::RunOutcome::Reached(Time::md(at))
    );
    let md = &mut system.machine.sys;
    let board = &mut md.island.board;
    let chips = &mut md.chips;
    assert_eq!(chips.console.vdp.raster().observed_irq().ipl, 6);
    let facts = RefCell::new(Vec::new());
    let mut ack = |level: u8, tick: u64| {
        let req = CycleReq {
            kind: CycleKind::Iack,
            addr: 0xff_fff0 | u32::from(level) << 1,
            ..CycleReq::default()
        };
        let route = board.route(&req);
        let cause = bus_cause(
            &req,
            route,
            Timing {
                grant: tick,
                end: Some(tick + 1),
                effect: Some(tick),
                sample: SampleAt::None,
            },
            CycleStatus::Ok,
            false,
        );
        chips.apply(Capture(&facts, cause), route, &req, tick);
        let mut edges = DeviceEdges {
            board,
            at: tick,
            receivers: &super::super::chips::RECEIVERS,
            own_master: Some(2),
            exact: false,
            svp: None,
            foreign: 0,
            invalid_access: None,
            updated: 0,
            fence: 0,
        };
        chips.change(Capture(&facts, obs::Cause::Device), &mut edges);
    };
    ack(6, at);
    ack(4, at + 1);
    ack(4, at + 2); // already clear
    let f = facts.borrow();
    for (tick, level, cleared) in [(at, 6, 4), (at + 1, 4, 2), (at + 2, 4, 0)] {
        assert!(f.iter().any(|e| e.at == Time::md(tick) && matches!(e.context.detail, obs::Detail::Acknowledge { level: l, before, after } if l == level && before.pending ^ after.pending == cleared)));
    }
    let lines: Vec<_> = f
        .iter()
        .filter(|e| e.at == Time::md(at) && e.kind == obs::KIND_IRQ_LINE)
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().any(|e| e.slot == 5 && matches!(e.context.detail, obs::Detail::Ipl { before, after, .. } if before.ipl == 6 && after.ipl == 4)));
    assert!(lines.iter().any(|e| e.slot == 6
        && matches!(
            e.context.detail,
            obs::Detail::Interrupt { from: 1, to: 0, .. }
        )));
}
