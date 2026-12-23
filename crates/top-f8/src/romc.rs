// SPDX-License-Identifier: MPL-2.0
//! The five ROMC lines: the command the CPU gives every memory device in each
//! machine cycle (crate header, "Register / port map" and §2).

/// Length of one machine cycle in periods of the clock Φ (crate header §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum CycleLength {
    /// Four periods of Φ.
    Short,
    /// Six periods of Φ.
    Long,
}

impl CycleLength {
    /// Periods of Φ in the cycle.
    #[must_use]
    pub const fn phi(self) -> u8 {
        match self {
            Self::Short => 4,
            Self::Long => 6,
        }
    }
}

/// One of the 32 ROMC states. The discriminant is the value on the five lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Romc {
    /// 00: memory at PC0 drives the opcode; PC0 increments.
    FetchOpcode = 0x00,
    /// 01: memory at PC0 drives a displacement; it is added to PC0 as a signed byte.
    BranchRelative = 0x01,
    /// 02: memory at DC0 drives the bus; DC0 increments.
    ReadData = 0x02,
    /// 03: memory at PC0 drives an immediate operand; PC0 increments.
    FetchOperand = 0x03,
    /// 04: PC0 takes the value of PC1.
    ReturnAddress = 0x04,
    /// 05: the bus byte is stored at DC0; DC0 increments.
    WriteData = 0x05,
    /// 06: the high byte of DC0 drives the bus.
    DriveDc0High = 0x06,
    /// 07: the high byte of PC1 drives the bus.
    DrivePc1High = 0x07,
    /// 08: PC1 takes PC0; the bus byte (zero from the CPU) loads both halves of PC0.
    Reset = 0x08,
    /// 09: the low byte of DC0 drives the bus.
    DriveDc0Low = 0x09,
    /// 0A: the bus byte is added to DC0 as a signed byte.
    AddToDc0 = 0x0a,
    /// 0B: the low byte of PC1 drives the bus.
    DrivePc1Low = 0x0b,
    /// 0C: memory at PC0 drives the bus; the byte loads the low half of PC0.
    FetchPc0Low = 0x0c,
    /// 0D: PC1 takes PC0 plus one; PC0 is unchanged.
    SaveNextAddress = 0x0d,
    /// 0E: memory at PC0 drives the bus; the byte loads the low half of DC0.
    FetchDc0Low = 0x0e,
    /// 0F: the interrupting device drives the low vector byte; PC1 takes PC0;
    /// the byte loads the low half of PC0.
    InterruptVectorLow = 0x0f,
    /// 10: the interrupt priority chain is frozen.
    FreezeInterrupt = 0x10,
    /// 11: memory at PC0 drives the bus; the byte loads the high half of DC0.
    FetchDc0High = 0x11,
    /// 12: PC1 takes PC0; the bus byte loads the low half of PC0.
    CallLow = 0x12,
    /// 13: the interrupting device drives the high vector byte into the high
    /// half of PC0 and clears its request.
    InterruptVectorHigh = 0x13,
    /// 14: the bus byte loads the high half of PC0.
    LoadPc0High = 0x14,
    /// 15: the bus byte loads the high half of PC1.
    LoadPc1High = 0x15,
    /// 16: the bus byte loads the high half of DC0.
    LoadDc0High = 0x16,
    /// 17: the bus byte loads the low half of PC0.
    LoadPc0Low = 0x17,
    /// 18: the bus byte loads the low half of PC1.
    LoadPc1Low = 0x18,
    /// 19: the bus byte loads the low half of DC0.
    LoadDc0Low = 0x19,
    /// 1A: the bus byte is written to the I/O port addressed in the cycle before.
    PortWrite = 0x1a,
    /// 1B: the I/O port addressed in the cycle before drives the bus.
    PortRead = 0x1b,
    /// 1C: no memory-device action. The CPU may drive a port address.
    Idle = 0x1c,
    /// 1D: DC0 and DC1 trade values in devices that have DC1.
    SwapDataCounters = 0x1d,
    /// 1E: the low byte of PC0 drives the bus.
    DrivePc0Low = 0x1e,
    /// 1F: the high byte of PC0 drives the bus.
    DrivePc0High = 0x1f,
}

impl Romc {
    /// The value on the ROMC4..ROMC0 lines.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self as u8
    }
}
