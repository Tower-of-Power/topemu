// SPDX-License-Identifier: MPL-2.0
//! History of CD BIOS calls, paired from retained instruction starts. The
//! interface and the rules are specified in [`top_core::jag::cd_bios`].

use alloc::vec::Vec;

use top_core::jag::cd_bios::{Instruction, Player, Transport};
use top_host_api::{
    JagCdBiosCall, JagCdBiosEnd, JagCdBiosResult, JagCdBiosRow, JagCdPlayer, JagCdPosition,
    JagCdTransport, JagHistory,
};

use super::device_debug::History;

const LIMIT: usize = 512;

pub(super) fn player(sample: Player) -> JagCdPlayer {
    JagCdPlayer {
        transport: match sample.transport {
            Transport::Reset => JagCdTransport::Reset,
            Transport::TrayOpen => JagCdTransport::TrayOpen,
            Transport::NoDisc => JagCdTransport::NoDisc,
            Transport::SpinUp => JagCdTransport::SpinUp,
            Transport::Stopped => JagCdTransport::Stopped,
            Transport::Seeking => JagCdTransport::Seeking,
            Transport::Playing => JagCdTransport::Playing,
            Transport::Paused => JagCdTransport::Paused,
        },
        volume: sample.volume,
        to_jerry: sample.to_jerry,
        sub_control: sample.sub_control,
        sub_data: sample.sub_data,
        position: sample.position.map(|q| JagCdPosition {
            track: q.track,
            index: q.index,
            data: q.data,
            relative: q.relative,
            absolute: q.absolute,
        }),
        dsp_pc: sample.dsp_pc,
        gpu_pc: sample.gpu_pc,
    }
}

/// A call that has not returned.
struct Open {
    number: u64,
    sp: u32,
    return_pc: Option<u32>,
}

#[derive(Default)]
pub(super) struct Calls {
    rows: History<JagCdBiosRow, LIMIT>,
    open: Vec<Open>,
}

impl Calls {
    pub fn view(&self) -> JagHistory<JagCdBiosRow> {
        self.rows.view()
    }

    /// Where the open calls will return.
    pub fn returns(&self) -> Vec<u32> {
        self.open.iter().filter_map(|open| open.return_pc).collect()
    }

    pub fn reset(&mut self, at: u64) {
        self.finish(|_| true, |_| JagCdBiosEnd::Reset { at });
    }

    pub fn retain(&mut self, at: u64, now: Instruction) {
        let returning = |open: &&Open| open.return_pc == Some(now.pc) && now.sp > open.sp;
        if let Some(sp) = self.open.iter().rev().find(returning).map(|open| open.sp) {
            // One entry that jumps to another returns together with it.
            self.finish(
                |open| open.sp == sp && open.return_pc == Some(now.pc),
                |call| JagCdBiosEnd::Returned {
                    at,
                    result: result(call, now),
                },
            );
        }
        let Some((slot, sample)) = now.entry else {
            return;
        };
        let Some(&call) = JagCdBiosCall::ALL.get(usize::from(slot)) else {
            return;
        };
        let return_pc = now.stack.map(|pc| pc & 0x00ff_ffff);
        self.finish(
            |open| open.sp == now.sp && open.return_pc != return_pc,
            |_| JagCdBiosEnd::Abandoned { at },
        );
        self.open.push(Open {
            number: self.rows.next_number(),
            sp: now.sp,
            return_pc,
        });
        self.rows.push(JagCdBiosRow {
            start: at,
            call,
            return_pc,
            data: now.data,
            address: now.address,
            version: now.version,
            player: player(sample),
            end: JagCdBiosEnd::Running,
        });
        let first = self.rows.omitted;
        self.open.retain(|open| open.number >= first);
    }

    fn finish(
        &mut self,
        ended: impl Fn(&Open) -> bool,
        end: impl Fn(JagCdBiosCall) -> JagCdBiosEnd,
    ) {
        let Self { rows, open } = self;
        open.retain(|open| {
            let ended = ended(open);
            if ended && let Some(row) = rows.get_mut(open.number) {
                row.end = end(row.call);
            }
            !ended
        });
    }
}

fn result(call: JagCdBiosCall, now: Instruction) -> JagCdBiosResult {
    if call == JagCdBiosCall::Pointer {
        JagCdBiosResult::Pointers(now.address)
    } else if call.sets_err_flag() {
        now.err_flag
            .map_or(JagCdBiosResult::None, JagCdBiosResult::ErrFlag)
    } else {
        JagCdBiosResult::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACK: u32 = 0x300c;
    const STOP: u32 = 0x301e;

    fn start(pc: u32, sp: u32, stack: u32) -> Instruction {
        Instruction {
            pc,
            sp,
            data: [0; 3],
            address: [0; 2],
            stack: Some(stack),
            version: None,
            err_flag: Some(7),
            entry: top_core::jag::cd_bios::slot(pc).map(|slot| (slot, Player::default())),
        }
    }

    fn ends(calls: &Calls) -> Vec<JagCdBiosEnd> {
        calls.view().entries.iter().map(|row| row.end).collect()
    }

    const fn returned(at: u64) -> JagCdBiosEnd {
        JagCdBiosEnd::Returned {
            at,
            result: JagCdBiosResult::ErrFlag(7),
        }
    }

    #[test]
    fn a_call_from_an_interrupt_closes_before_the_interrupted_one() {
        let mut calls = Calls::default();
        calls.retain(10, start(ACK, 0x1000, 0x5000));
        calls.retain(20, start(STOP, 0x0f00, 0x6000));
        assert_eq!(calls.returns(), [0x5000, 0x6000]);
        // The outer return address, still inside the call.
        calls.retain(25, start(0x5000, 0x0f00, 0));
        assert_eq!(ends(&calls), [JagCdBiosEnd::Running; 2]);
        calls.retain(30, start(0x6000, 0x0f04, 0));
        assert_eq!(ends(&calls), [JagCdBiosEnd::Running, returned(30)]);
        calls.retain(40, start(0x5000, 0x1004, 0));
        assert_eq!(ends(&calls), [returned(40), returned(30)]);
        assert!(calls.returns().is_empty());
    }

    #[test]
    fn an_entry_that_jumps_to_another_returns_with_it() {
        let mut calls = Calls::default();
        calls.retain(10, start(STOP, 0x1000, 0x5000));
        calls.retain(12, start(ACK, 0x1000, 0x5000));
        calls.retain(20, start(0x5000, 0x1004, 0));
        assert_eq!(ends(&calls), [returned(20); 2]);
    }

    #[test]
    fn a_reused_stack_position_abandons_the_call_and_reset_ends_the_rest() {
        let mut calls = Calls::default();
        calls.retain(10, start(ACK, 0x1000, 0x5000));
        calls.retain(20, start(STOP, 0x1000, 0x6000));
        calls.reset(30);
        assert_eq!(
            ends(&calls),
            [
                JagCdBiosEnd::Abandoned { at: 20 },
                JagCdBiosEnd::Reset { at: 30 }
            ]
        );
        assert!(calls.returns().is_empty());
    }

    #[test]
    fn a_full_history_forgets_the_oldest_call() {
        let mut calls = Calls::default();
        calls.retain(1, start(ACK, 0x4000, 0x5000));
        for at in 0..LIMIT as u64 {
            calls.retain(10 + 2 * at, start(STOP, 0x1000, 0x6000));
            calls.retain(11 + 2 * at, start(0x6000, 0x1004, 0));
        }
        let view = calls.view();
        assert_eq!(view.entries.len(), LIMIT);
        assert_eq!(view.omitted, 1);
        assert!(calls.returns().is_empty());
        assert_eq!(view.entries[0].end, returned(11));
    }
}
