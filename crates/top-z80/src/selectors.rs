// SPDX-License-Identifier: MPL-2.0
use crate::{Cond, Kind};

impl Kind {
    pub(crate) const fn is_reset(self) -> bool {
        match self {
            Kind::Reset => true,
            Kind::Opcode
            | Kind::Operand
            | Kind::Read
            | Kind::Write
            | Kind::PortRead
            | Kind::PortWrite
            | Kind::Internal
            | Kind::Acknowledge
            | Kind::DummyM1 => false,
        }
    }

    pub(crate) const fn is_internal(self) -> bool {
        match self {
            Kind::Internal => true,
            Kind::Opcode
            | Kind::Operand
            | Kind::Read
            | Kind::Write
            | Kind::PortRead
            | Kind::PortWrite
            | Kind::Acknowledge
            | Kind::DummyM1
            | Kind::Reset => false,
        }
    }

    pub(crate) const fn is_dummy_m1(self) -> bool {
        match self {
            Kind::DummyM1 => true,
            Kind::Opcode
            | Kind::Operand
            | Kind::Read
            | Kind::Write
            | Kind::PortRead
            | Kind::PortWrite
            | Kind::Internal
            | Kind::Acknowledge
            | Kind::Reset => false,
        }
    }

    pub(crate) const fn uses_pc(self) -> bool {
        match self {
            Kind::Opcode | Kind::Operand | Kind::Acknowledge | Kind::DummyM1 => true,
            Kind::Read
            | Kind::Write
            | Kind::PortRead
            | Kind::PortWrite
            | Kind::Internal
            | Kind::Reset => false,
        }
    }

    pub(crate) const fn refreshes(self) -> bool {
        match self {
            Kind::Opcode | Kind::DummyM1 | Kind::Acknowledge => true,
            Kind::Operand
            | Kind::Read
            | Kind::Write
            | Kind::PortRead
            | Kind::PortWrite
            | Kind::Internal
            | Kind::Reset => false,
        }
    }
}

impl Cond {
    pub(crate) const fn is_next(self) -> bool {
        match self {
            Cond::Next => true,
            Cond::Fallthrough | Cond::Final | Cond::Repeat | Cond::Taken => false,
        }
    }
}
