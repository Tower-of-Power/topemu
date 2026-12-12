// SPDX-License-Identifier: MPL-2.0
use crate::Kind;

impl Kind {
    /// The read of a read-modify-write, whose grant takes the bus lock.
    pub(crate) const fn is_rmw_read(self) -> bool {
        match self {
            Kind::RmwRead => true,
            Kind::Pin
            | Kind::Idle
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    /// The internal step between a read-modify-write's read and write.
    pub(crate) const fn is_rmw_idle(self) -> bool {
        match self {
            Kind::RmwIdle => true,
            Kind::Pin
            | Kind::Idle
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwWrite => false,
        }
    }

    /// The write of a read-modify-write, whose grant ends the bus lock.
    pub(crate) const fn is_rmw_write(self) -> bool {
        match self {
            Kind::RmwWrite => true,
            Kind::Pin
            | Kind::Idle
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle => false,
        }
    }

    pub(crate) const fn is_pin(self) -> bool {
        match self {
            Kind::Pin => true,
            Kind::Idle
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_iack(self) -> bool {
        match self {
            Kind::Iack => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_write_byte(self) -> bool {
        match self {
            Kind::WriteByte => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_fetch(self) -> bool {
        match self {
            Kind::Fetch => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_idle(self) -> bool {
        match self {
            Kind::Idle => true,
            Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_write_high(self) -> bool {
        match self {
            Kind::WriteHigh => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_long_write(self) -> bool {
        match self {
            Kind::WriteHigh | Kind::WriteLow => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_write_low(self) -> bool {
        match self {
            Kind::WriteLow => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_write_word(self) -> bool {
        match self {
            Kind::WriteWord => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_read_low(self) -> bool {
        match self {
            Kind::ReadLow => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_read_high(self) -> bool {
        match self {
            Kind::ReadHigh => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_memory_write(self) -> bool {
        match self {
            Kind::WriteByte | Kind::WriteWord | Kind::WriteHigh | Kind::WriteLow => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_byte_read_or_idle(self) -> bool {
        match self {
            Kind::Idle | Kind::ReadByte | Kind::ProgramByte => true,
            Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_low_read(self) -> bool {
        match self {
            Kind::ReadLow | Kind::ProgramLow => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }

    pub(crate) const fn is_high_read(self) -> bool {
        match self {
            Kind::ReadHigh | Kind::ProgramHigh => true,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => false,
        }
    }
}
