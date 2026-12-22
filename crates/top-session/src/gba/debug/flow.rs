// SPDX-License-Identifier: MPL-2.0
//! Accepted call, exceptional transfer, and BIOS return observations.

use alloc::collections::VecDeque;
use top_core::gba::{ArmDebugContext, ArmDebugEvent, GbaCut};
use top_host_api::{
    CallHistory, GbaSwiCall, GbaSwiLog,
    observe::{StackBoundary, StackFlow, StackLevel},
};

const HISTORY_LEN: usize = 256;
pub(super) const T: u32 = 1 << 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ReturnSite {
    pub pc: u32,
    pub mode: u32,
    pub sp: Option<u32>,
}

impl ReturnSite {
    pub fn from_caller(caller: ArmDebugContext, pc: u32) -> Self {
        Self {
            pc,
            mode: caller.cpsr & 0x3f,
            sp: Some(caller.sp),
        }
    }

    pub fn matches(self, context: ArmDebugContext) -> bool {
        self.pc == context.pc
            && self.mode == context.cpsr & 0x3f
            && self.sp.is_none_or(|sp| sp == context.sp)
    }
}

struct Frame {
    target: u32,
    site: ReturnSite,
    swi: Option<u64>,
    entered: bool,
}

#[derive(Default)]
pub(super) struct Flow {
    frames: Vec<Frame>,
    transfers: VecDeque<(StackBoundary, u16)>,
    incomplete: bool,
    pub swi_enabled: bool,
    calls: VecDeque<(u64, GbaSwiCall)>,
    next_call: u64,
    dropped: u64,
}

use alloc::vec::Vec;

impl Flow {
    pub fn clear(&mut self) {
        let swi_enabled = self.swi_enabled;
        *self = Self {
            swi_enabled,
            ..Self::default()
        };
    }

    pub fn clear_swi(&mut self) {
        self.calls.clear();
        self.dropped = 0;
        for frame in &mut self.frames {
            frame.swi = None;
        }
    }

    pub fn return_site(&self) -> Option<ReturnSite> {
        self.frames.last().map(|frame| frame.site)
    }

    pub fn entries(&self) -> impl Iterator<Item = u32> + '_ {
        self.frames
            .iter()
            .filter(|frame| frame.entered)
            .map(|frame| frame.target)
    }

    pub fn history(&self) -> CallHistory {
        CallHistory {
            events: self.transfers.iter().copied().collect(),
            approximate: self.incomplete,
        }
    }

    pub fn swi_log(&self) -> GbaSwiLog {
        GbaSwiLog {
            calls: self.calls.iter().map(|(_, call)| *call).collect(),
            dropped: self.dropped,
        }
    }

    pub fn observe(&mut self, at: GbaCut, event: ArmDebugEvent) {
        match event {
            ArmDebugEvent::Call {
                caller,
                target,
                return_pc,
            } => {
                self.enter(caller, target, return_pc, None, false);
                let caller = level(caller);
                self.transfer(
                    at,
                    target,
                    caller,
                    StackFlow::Call { return_pc, caller },
                    None,
                );
            }
            ArmDebugEvent::Exception {
                caller,
                vector,
                return_pc,
                swi,
            } => {
                let id = swi.filter(|_| self.swi_enabled).map(|number| {
                    let id = self.next_call;
                    self.next_call = id.wrapping_add(1);
                    if self.calls.len() == HISTORY_LEN {
                        self.calls.pop_front();
                        self.dropped = self.dropped.saturating_add(1);
                    }
                    self.calls.push_back((
                        id,
                        GbaSwiCall {
                            at: at.into(),
                            pc: caller.pc,
                            number,
                            args: caller.args,
                            result: None,
                        },
                    ));
                    id
                });
                self.enter(caller, vector, return_pc, id, true);
                let caller = level(caller);
                let (flow, interrupt_frame) = if vector == 0x18 {
                    (StackFlow::Interrupt, Some((return_pc, caller)))
                } else {
                    (
                        StackFlow::Exception {
                            vector: u8::try_from(vector).unwrap_or_default(),
                            return_pc,
                            caller,
                        },
                        None,
                    )
                };
                self.transfer(at, vector, caller, flow, interrupt_frame);
            }
            ArmDebugEvent::Retired(context) => self.observe_return(at, context),
            ArmDebugEvent::Instruction { .. } => {}
        }
    }

    fn enter(
        &mut self,
        caller: ArmDebugContext,
        target: u32,
        return_pc: u32,
        swi: Option<u64>,
        entered: bool,
    ) {
        if self.frames.len() == HISTORY_LEN {
            self.frames.remove(0);
            self.incomplete = true;
        }
        self.frames.push(Frame {
            target,
            site: ReturnSite::from_caller(caller, return_pc),
            swi,
            entered,
        });
    }

    fn observe_return(&mut self, at: GbaCut, context: ArmDebugContext) {
        let Some(top) = self.frames.last_mut() else {
            return;
        };
        if !top.entered {
            top.entered = true;
            return;
        }
        let Some(index) = self
            .frames
            .iter()
            .rposition(|frame| frame.site.matches(context))
        else {
            return;
        };
        if index + 1 != self.frames.len() {
            self.incomplete = true;
        }
        let swi = self.frames[index].swi;
        self.frames.truncate(index);
        if let Some(id) = swi
            && let Some((_, call)) = self.calls.iter_mut().rev().find(|(key, _)| *key == id)
        {
            call.result = Some(context.args);
        }
        let destination = level(context);
        self.transfer(
            at,
            context.pc,
            destination,
            StackFlow::Return {
                popped: destination,
            },
            None,
        );
    }

    fn transfer(
        &mut self,
        at: GbaCut,
        pc: u32,
        level: StackLevel,
        flow: StackFlow,
        interrupt_frame: Option<(u32, StackLevel)>,
    ) {
        if self.transfers.len() == HISTORY_LEN {
            self.transfers.pop_front();
        }
        self.transfers.push_back((
            StackBoundary {
                at: at.edge(),
                pc,
                level,
                flow,
                interrupt_frame,
            },
            0,
        ));
    }
}

fn level(context: ArmDebugContext) -> StackLevel {
    StackLevel {
        sp: context.sp,
        supervisor: context.cpsr & 0x1f != 0x10,
    }
}
