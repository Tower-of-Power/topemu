// SPDX-License-Identifier: MPL-2.0
//! Schedule HDB passes and scanout spans on the same raster used by Exact.

use top_bus::{CycleKind, Observer};
use top_tom::{
    op::{self, Interrupt, LineBus},
    raster::Raster,
};

use crate::{
    exec::{Exec, Execution},
    jag::{
        av::VideoCapture,
        board::Board,
        bus::{Arbiter, Target, arbiter::Request, deadline},
        device::Signals,
        machine::OP,
    },
    profile::{Hooks, Stage},
};

pub(in crate::jag) fn event(board: &Board, period: u64) -> u64 {
    let next = board.state.next_system;
    if board.op.can_skip_clocks(&board.tom.raster, next) {
        deadline(next, board.tom.raster.board_fence(), period)
    } else {
        next
    }
}

/// Advance stable scanout up to an exclusive fence. A caller must first
/// handle any HDB, PIT or half-line edge strictly before this limit.
pub(in crate::jag) fn advance(
    board: &mut Board,
    period: u64,
    limit: u64,
    video: &mut VideoCapture,
) {
    let mut at = board.state.next_system;
    let end = limit.div_ceil(period).saturating_mul(period);
    while at < end {
        let n = board
            .tom
            .raster
            .advance_scanout(at, period, (end - at) / period, video);
        if n == 0 {
            let mut signals = Signals::default();
            board.tom.sample_video(at, &mut signals, video);
            debug_assert_eq!((signals.tom, signals.gpu), (0, 0));
        }
        at = deadline(at, n.max(1), period);
    }
    board.state.next_system = at;
}

pub(in crate::jag) fn handoff<X: Exec>(
    board: &mut Board,
    bus: &mut Arbiter,
    at: u64,
    signals: &mut Signals,
    run: &mut Execution<'_, X>,
) {
    let hooks = run.exec.hooks();
    if !board.op.can_draw_inline(at) || !bus.can_inline_op(at) {
        #[cfg(feature = "jag-play-stats")]
        if let Some(stats) = &mut board.play_counters
            && board.op.engine.pass().is_some_and(|pass| pass.start == at)
        {
            let count = &mut stats.object_processor.bus_unavailable;
            *count = count.saturating_add(1);
        }
        return;
    }
    let Some(clocks) = board.tom.raster.clocks_to_next_hdb() else {
        #[cfg(feature = "jag-play-stats")]
        if let Some(stats) = &mut board.play_counters {
            let count = &mut stats.object_processor.no_hdb_budget;
            *count = count.saturating_add(1);
        }
        return;
    };
    let _objects = hooks.scope(Stage::JagObjects);
    let mut engine = core::mem::take(&mut board.op.engine);
    let mut raster = core::mem::replace(&mut board.tom.raster, Raster::new(false));
    // Leave the next HDB free for arbitration even if every pass overruns.
    #[cfg(feature = "jag-play-stats")]
    let mut device_target = false;
    let adapter = Inline {
        board,
        bus,
        run,
        at,
        hooks,
        #[cfg(feature = "jag-play-stats")]
        device_target: &mut device_target,
    };
    let (clocks, irq) = engine.play_line(&mut raster, at, clocks - 1, adapter);
    #[cfg(feature = "jag-play-stats")]
    if !engine.idle()
        && let Some(stats) = &mut board.play_counters
    {
        let count = if device_target {
            &mut stats.object_processor.bus_target
        } else {
            &mut stats.object_processor.hdb_budget
        };
        *count = count.saturating_add(1);
    }
    board.tom.raster = raster;
    board.op.engine = engine;
    bus.charge_play(at, clocks);
    match irq {
        Some(Interrupt::Gpu) => signals.gpu |= 1 << 3,
        Some(Interrupt::Host) => signals.tom |= 1 << 2,
        None => {}
    }
}

struct Inline<'a, 'b, H, X: Exec> {
    board: &'a mut Board,
    bus: &'a mut Arbiter,
    run: &'a mut Execution<'b, X>,
    at: u64,
    hooks: H,
    #[cfg(feature = "jag-play-stats")]
    device_target: &'a mut bool,
}

impl<H: Hooks, X: Exec> LineBus for Inline<'_, '_, H, X> {
    const DRAW: bool = X::Obs::DRAW_LIST;

    fn latched(&mut self, engine: &op::ObjectProcessor, raster: &Raster, stage: op::Stage) {
        self.run.present(|obs| {
            super::super::draw::latched(
                obs,
                self.board,
                self.bus.state.memcon1,
                engine,
                raster,
                stage,
            );
        });
    }

    fn written(&mut self, word: usize, data: &[u16]) {
        self.run
            .present(|obs| super::super::draw::written(obs, word, data));
    }

    fn transfer(&mut self, slot: op::Transfer, remaining: u64) -> Option<(u64, u64)> {
        let board = &mut *self.board;
        let bus = &mut *self.bus;
        let at = self.at;
        let hooks = self.hooks;
        let kind = if slot.write.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        };
        let req = Request {
            owner: OP,
            addr: slot.address,
            width: 8,
            kind,
            data: slot.write.unwrap_or_default(),
            byte_enable: u8::MAX,
            ..Request::default()
        };
        // DRAM needs no target check. A phrase costs at most 80 clocks, so
        // only a smaller remainder has to be probed before the transfer.
        if remaining >= 80
            && let Some(reply) = bus.play_dram(board, OP, kind, req.addr, req.width, req.data)
        {
            hooks.work(Stage::JagObjects, 1);
            return Some(reply);
        }
        // Any live ASIC or CD aperture needs the normal board scheduler.
        let target = board.decode(req.addr, OP, kind, 0, bus.state.memcon1);
        if !matches!(
            target,
            Target::Dram0 | Target::Dram1 | Target::Console | Target::Hole
        ) {
            #[cfg(feature = "jag-play-stats")]
            {
                *self.device_target = true;
            }
            return None;
        }
        let reply = bus.play_op_transfer(req, board, at, remaining);
        if reply.is_some() {
            hooks.work(Stage::JagObjects, 1);
        }
        reply
    }
}
