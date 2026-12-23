// SPDX-License-Identifier: MPL-2.0
//! Charge an inline Tom command at launch. Slots with side effects outside
//! DRAM fall back to the exact adapter before the first such transfer.

use top_bus::CycleKind;

use crate::{
    jag::{
        board::Board,
        bus::{Arbiter, Target, arbiter::Request},
        machine::BLITTER,
    },
    profile::{Hooks, Stage},
};

pub(in crate::jag) fn launch(board: &mut Board, bus: &mut Arbiter, at: u64, hooks: impl Hooks) {
    if !board.blitter.can_burst() {
        return;
    }
    let mut blitter = core::mem::take(&mut board.blitter);
    blitter.burst(at, bus.period, |slot| {
        let kind = if slot.write.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        };
        let addr = slot.address & 0xff_ffff;
        for address in [
            addr,
            addr.wrapping_add(u32::from(slot.width) - 1) & 0xff_ffff,
        ] {
            let target = board.decode(address, BLITTER, kind, 0, bus.state.memcon1);
            if !matches!(target, Target::Dram0 | Target::Dram1 | Target::Hole) {
                return None;
            }
        }
        hooks.work(Stage::JagBlitter, 1);
        if let Some(result) = bus.play_dram(
            board,
            BLITTER,
            kind,
            addr,
            slot.width,
            slot.write.unwrap_or_default(),
        ) {
            return Some(result);
        }
        let req = Request {
            owner: BLITTER,
            addr,
            width: slot.width,
            kind,
            data: slot.write.unwrap_or_default(),
            byte_enable: u8::MAX,
            ..Request::default()
        };
        let (data, _, clocks) = bus.play_transfer(req, board, at, None);
        Some((data, clocks))
    });
    board.blitter = blitter;
}
