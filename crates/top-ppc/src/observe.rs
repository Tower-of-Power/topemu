// SPDX-License-Identifier: MPL-2.0
//! Observation of the executor by a debugger or a trace writer.
//!
//! [`Cpu::step`](crate::Cpu::step) runs with the observer `()`, whose empty
//! methods the compiler removes. Memory accesses are seen by wrapping the
//! [`Bus`](crate::Bus), which every transfer passes through.

use crate::exception::Exception;
use crate::reg::Registers;

/// Receives what [`Cpu::step_observed`](crate::Cpu::step_observed) does. An
/// observer cannot change the processor.
pub trait Observer {
    /// The instruction `word` at `reg.pc` is about to execute. Called once,
    /// before its first part.
    fn instruction(&mut self, reg: &Registers, word: u32) {
        let _ = (reg, word);
    }

    /// An exception was taken; `reg` is the state its handler starts from.
    fn exception(&mut self, reg: &Registers, exception: Exception) {
        let _ = (reg, exception);
    }
}

impl Observer for () {}
