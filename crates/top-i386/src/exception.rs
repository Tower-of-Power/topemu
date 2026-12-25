// SPDX-License-Identifier: MPL-2.0
//! Exception vectors, error codes and the double-fault rule
//! \[1, sections 9.7 and 9.8].

use crate::descriptor::Selector;

/// Processor exceptions by vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Exception {
    /// Divide error.
    Divide = 0,
    /// Debug: single step, breakpoint registers, task switch trap.
    Debug = 1,
    /// Non-maskable interrupt.
    Nmi = 2,
    /// `INT 3`.
    Breakpoint = 3,
    /// `INTO` with the overflow flag set.
    Overflow = 4,
    /// `BOUND` out of range.
    Bounds = 5,
    /// Undefined opcode.
    InvalidOpcode = 6,
    /// Escape or `WAIT` that `CR0` traps.
    CoprocessorNotAvailable = 7,
    /// A second fault during the delivery of a first.
    DoubleFault = 8,
    /// Coprocessor operand outside its segment.
    CoprocessorOverrun = 9,
    /// Invalid task state segment.
    InvalidTss = 10,
    /// Segment or gate not present.
    NotPresent = 11,
    /// Stack fault.
    Stack = 12,
    /// General protection.
    GeneralProtection = 13,
    /// Page fault.
    PageFault = 14,
    /// Coprocessor error.
    CoprocessorError = 16,
}

/// Group of an exception in the double-fault rule \[1, table 9-3].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Never takes part in a double fault.
    Benign,
    /// Divide, overrun and the segment faults.
    Contributory,
    /// Page fault.
    Page,
}

/// What the processor does with an exception raised while it delivers another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Deliver the second one normally.
    Serial,
    /// Deliver a double fault instead.
    Double,
    /// Stop until reset or a non-maskable interrupt.
    Shutdown,
}

impl Exception {
    /// Interrupt vector.
    #[must_use]
    pub const fn vector(self) -> u8 {
        self as u8
    }

    /// Whether protected mode pushes an error code. Real mode never does.
    #[must_use]
    pub const fn has_error_code(self) -> bool {
        matches!(
            self,
            Self::DoubleFault
                | Self::InvalidTss
                | Self::NotPresent
                | Self::Stack
                | Self::GeneralProtection
                | Self::PageFault
        )
    }

    /// Whether it is a fault: the handler can return to the instruction, and
    /// the image of the flags has `RF` set \[1, 9.1 and 12.3]. A debug trap is
    /// not raised as an exception of an instruction, so [`Self::Debug`] is one.
    #[must_use]
    pub const fn restarts(self) -> bool {
        !matches!(
            self,
            Self::Nmi
                | Self::Breakpoint
                | Self::Overflow
                | Self::DoubleFault
                | Self::CoprocessorOverrun
        )
    }

    /// Group for the double-fault rule.
    #[must_use]
    pub const fn severity(self) -> Severity {
        match self {
            Self::Divide
            | Self::CoprocessorOverrun
            | Self::InvalidTss
            | Self::NotPresent
            | Self::Stack
            | Self::GeneralProtection => Severity::Contributory,
            Self::PageFault => Severity::Page,
            _ => Severity::Benign,
        }
    }

    /// Outcome of `second`, raised while `self` is delivered
    /// \[1, table 9-4]. Any exception during the delivery of a double fault
    /// shuts the processor down.
    #[must_use]
    pub const fn followed_by(self, second: Self) -> Outcome {
        if matches!(self, Self::DoubleFault) {
            return Outcome::Shutdown;
        }
        match (self.severity(), second.severity()) {
            (Severity::Contributory | Severity::Page, Severity::Contributory)
            | (Severity::Page, Severity::Page) => Outcome::Double,
            _ => Outcome::Serial,
        }
    }
}

/// Error code that names a selector. `external` marks a fault caused by an
/// event outside the program, such as a hardware interrupt.
#[must_use]
pub const fn selector_error(selector: Selector, external: bool) -> u16 {
    selector.error_code() | external as u16
}

/// Error code that names an interrupt table entry.
#[must_use]
pub const fn gate_error(vector: u8, external: bool) -> u16 {
    ((vector as u16) << 3) | 2 | external as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use Exception::{Breakpoint, DoubleFault, GeneralProtection, NotPresent, PageFault};

    #[test]
    fn double_fault_rule() {
        assert_eq!(NotPresent.followed_by(GeneralProtection), Outcome::Double);
        assert_eq!(NotPresent.followed_by(PageFault), Outcome::Serial);
        assert_eq!(PageFault.followed_by(PageFault), Outcome::Double);
        assert_eq!(PageFault.followed_by(NotPresent), Outcome::Double);
        assert_eq!(Breakpoint.followed_by(NotPresent), Outcome::Serial);
        assert_eq!(DoubleFault.followed_by(NotPresent), Outcome::Shutdown);
    }

    #[test]
    fn error_codes() {
        assert_eq!(selector_error(Selector(0x000b), true), 0x0009);
        assert_eq!(gate_error(0x0d, false), 0x006a);
        assert!(PageFault.has_error_code() && !Breakpoint.has_error_code());
    }
}
