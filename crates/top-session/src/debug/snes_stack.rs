// SPDX-License-Identifier: MPL-2.0
//! Opt-in observed call stacks for the SNES S-CPU (65C816) and SPC700.
//!
//! Host-only session metadata, never serialized into a savestate and costing
//! nothing when disabled. Frames are tracked purely from observer callbacks:
//! - S-CPU: `JSR`, `JSL`, `BRK`, `COP`, hardware `NMI`/`IRQ`/`ABORT` entry,
//!   and `RTS`/`RTL`/`RTI` return/unwind.
//! - SPC700: `CALL`, `PCALL`, `TCALL`, `BRK`, and `RET`/`RETI` return/unwind.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::observe::{StackBoundary, StackFlow, StackLevel};
use top_host_api::CallHistory;

/// Maximum retained active frames per CPU.
pub const MAX_CALL_STACK: usize = 256;
/// Maximum retained call/return boundary events per CPU (`CallHistory`).
pub const MAX_CALL_HISTORY: usize = 64;

/// Control transfer kind that opened an observed SNES call-stack frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesCallKind {
    /// S-CPU `JSR` (absolute or indexed indirect) or SPC700 `CALL`.
    Call,
    /// S-CPU 24-bit `JSL`.
    LongCall,
    /// SPC700 `PCALL` (`$FF00 | u`).
    PageCall,
    /// SPC700 `TCALL n` (`0..=15`).
    TableCall(u8),
    /// Software interrupt (`BRK`/`COP` on S-CPU, `BRK` on SPC700).
    SoftwareInterrupt(u8),
    /// Hardware interrupt (`NMI`/`IRQ`/`ABORT` on S-CPU, carrying vector low byte).
    HardwareInterrupt(u8),
}

/// One active frame on an observed SNES call stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesCallFrame {
    pub kind: SnesCallKind,
    /// Address of the call instruction or interrupted instruction.
    pub call_pc: u32,
    /// Entry address of the callee or interrupt handler.
    pub target_pc: u32,
    /// Expected return address.
    pub return_pc: u32,
    /// Stack pointer before the call/interrupt pushed its frame.
    pub caller_sp: u16,
    /// Stack pointer immediately after the call/interrupt pushed its frame.
    pub entry_sp: u16,
    /// Edge in the CPU's native clock domain when the frame was entered.
    pub at: u64,
}

/// Per-CPU observed call stack and bounded boundary history.
pub(crate) struct SnesCallStack {
    frames: Vec<SnesCallFrame>,
    events: VecDeque<(StackBoundary, u16)>,
    approximate: bool,
    is_16bit_stack: bool,
}

impl SnesCallStack {
    #[must_use]
    pub(crate) const fn new(is_16bit_stack: bool) -> Self {
        Self {
            frames: Vec::new(),
            events: VecDeque::new(),
            approximate: false,
            is_16bit_stack,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
        self.events.clear();
        self.approximate = false;
    }

    #[must_use]
    pub(crate) fn frames(&self) -> &[SnesCallFrame] {
        &self.frames
    }

    #[must_use]
    pub(crate) fn history(&self) -> CallHistory {
        CallHistory {
            events: self.events.iter().copied().collect(),
            approximate: self.approximate,
        }
    }

    pub(crate) fn push_call(&mut self, frame: SnesCallFrame) {
        if self.frames.len() >= MAX_CALL_STACK {
            let _ = self.frames.remove(0);
            self.approximate = true;
        }
        self.frames.push(frame);
        let caller = StackLevel {
            sp: u32::from(frame.caller_sp),
            supervisor: false,
        };
        let level = StackLevel {
            sp: u32::from(frame.entry_sp),
            supervisor: false,
        };
        let (flow, interrupt_frame) = match frame.kind {
            SnesCallKind::Call
            | SnesCallKind::LongCall
            | SnesCallKind::PageCall
            | SnesCallKind::TableCall(_) => (
                StackFlow::Call {
                    return_pc: frame.return_pc,
                    caller,
                },
                None,
            ),
            SnesCallKind::SoftwareInterrupt(vector) => (
                StackFlow::Exception {
                    vector,
                    return_pc: frame.return_pc,
                    caller,
                },
                None,
            ),
            SnesCallKind::HardwareInterrupt(_) => {
                (StackFlow::Interrupt, Some((frame.return_pc, caller)))
            }
        };
        self.push_event(StackBoundary {
            at: frame.at,
            pc: frame.target_pc,
            level,
            flow,
            interrupt_frame,
        });
    }

    pub(crate) fn pop_return(&mut self, at: u64, return_pc: u32, popped_sp: u16, emulation: bool) {
        let popped = StackLevel {
            sp: u32::from(popped_sp),
            supervisor: false,
        };
        self.push_event(StackBoundary {
            at,
            pc: return_pc,
            level: popped,
            flow: StackFlow::Return { popped },
            interrupt_frame: None,
        });
        let Some(top) = self.frames.pop() else {
            self.approximate = true;
            return;
        };
        if self.stack_above(top.caller_sp, popped_sp, emulation) {
            while let Some(frame) = self.frames.last().copied() {
                if self.stack_above(frame.entry_sp, popped_sp, emulation) {
                    let _ = self.frames.pop();
                } else {
                    break;
                }
            }
        }
    }

    fn push_event(&mut self, boundary: StackBoundary) {
        if self.events.len() == MAX_CALL_HISTORY {
            let _ = self.events.pop_front();
        }
        self.events.push_back((boundary, 0));
    }

    fn stack_above(&self, base_sp: u16, popped_sp: u16, emulation: bool) -> bool {
        if self.is_16bit_stack {
            stack_above_cpu(base_sp, popped_sp, emulation)
        } else {
            stack_above_spc(base_sp.to_le_bytes()[0], popped_sp.to_le_bytes()[0])
        }
    }
}

/// Modular upward stack-pointer comparison for the 65C816.
/// Handles both native 16-bit stacks and emulation-mode `$0100..=$01FF` wrap.
#[must_use]
pub(crate) fn stack_above_cpu(caller_sp: u16, popped_sp: u16, emulation: bool) -> bool {
    if emulation && (caller_sp & 0xff00) == 0x0100 && (popped_sp & 0xff00) == 0x0100 {
        let distance = popped_sp.to_le_bytes()[0].wrapping_sub(caller_sp.to_le_bytes()[0]);
        (1..0x80).contains(&distance)
    } else {
        let distance = popped_sp.wrapping_sub(caller_sp);
        (1..0x8000).contains(&distance)
    }
}

/// Modular upward stack-pointer comparison for the SPC700's 8-bit page-1 stack.
#[must_use]
pub(crate) fn stack_above_spc(caller_sp: u8, popped_sp: u8) -> bool {
    let distance = popped_sp.wrapping_sub(caller_sp);
    (1..0x80).contains(&distance)
}
