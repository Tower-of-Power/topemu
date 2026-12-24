// SPDX-License-Identifier: MPL-2.0
//! What a program uses of the processor.

use core::fmt;

/// A feature that this crate does not execute yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// Virtual 8086 mode.
    Virtual8086,
    /// A task gate, a task state segment as a target, or `IRET` with `NT`.
    TaskSwitch,
    /// A port that the bitmap of the task decides about.
    PortBitmap,
    /// `MOV` with a debug register.
    DebugRegisters,
    /// `MOV` with a test register.
    TestRegisters,
    /// An instruction that no part of the executor takes. The decoder refuses
    /// every such encoding, so this is a defect of the crate.
    Instruction,
}

impl Feature {
    /// Name in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Virtual8086 => "virtual 8086 mode",
            Self::TaskSwitch => "task switch",
            Self::PortBitmap => "port permission bitmap",
            Self::DebugRegisters => "debug registers",
            Self::TestRegisters => "test registers",
            Self::Instruction => "unknown instruction",
        }
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
