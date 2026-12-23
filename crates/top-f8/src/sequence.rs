// SPDX-License-Identifier: MPL-2.0
//! Machine-cycle sequences (crate header §5). Every instruction ends in the
//! fetch of the next opcode (ROMC 00), which is not listed here: a sequence
//! holds only the cycles that come before that fetch, so the many one-cycle
//! instructions have an empty sequence and do their work during the fetch.

use crate::{
    decode::Op,
    romc::{CycleLength, Romc},
};

/// What the CPU puts on the data bus during a cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Drive {
    /// The CPU does not drive: a memory device or nothing does.
    None,
    /// The accumulator.
    A,
    /// A fixed scratchpad byte.
    Scratch(u8),
    /// The port number in the low four bits of the opcode (`INS`, `OUTS`).
    Port,
    /// Zero (reset, ROMC 08).
    Zero,
}

/// What the CPU does with the data bus at the end of a cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Latch {
    /// Nothing.
    None,
    /// The accumulator takes the byte, status unchanged.
    A,
    /// A fixed scratchpad byte takes the byte.
    Scratch(u8),
    /// The byte is the second operand of the instruction's arithmetic.
    Operand,
    /// The byte is the port number of `IN` or `OUT`; the CPU keeps it to
    /// recognise its own ports 0 and 1.
    PortAddress,
    /// The accumulator takes the byte from an I/O port and the status is set.
    Input,
    /// The addressed I/O port takes the accumulator (the CPU's own latch when
    /// the port is 0 or 1).
    Output,
    /// The instruction's internal work happens in this cycle.
    Execute,
}

/// One machine cycle before the closing fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Step {
    pub romc: Romc,
    pub length: CycleLength,
    pub drive: Drive,
    pub latch: Latch,
}

const fn long(romc: Romc, drive: Drive, latch: Latch) -> Step {
    Step {
        romc,
        length: CycleLength::Long,
        drive,
        latch,
    }
}

const fn short(romc: Romc, drive: Drive, latch: Latch) -> Step {
    Step {
        romc,
        length: CycleLength::Short,
        drive,
        latch,
    }
}

const fn bus_out(romc: Romc, drive: Drive) -> Step {
    long(romc, drive, Latch::None)
}

const fn bus_in(romc: Romc, latch: Latch) -> Step {
    long(romc, Drive::None, latch)
}

const fn internal(latch: Latch) -> Step {
    short(Romc::Idle, Drive::None, latch)
}

// Scratchpad bytes with fixed roles (crate header, register map).
const HU: u8 = 10;
const HL: u8 = 11;
const KU: u8 = 12;
const KL: u8 = 13;
const QU: u8 = 14;
const QL: u8 = 15;

const NONE: &[Step] = &[];
const LR_K_P: &[Step] = &[
    bus_in(Romc::DrivePc1High, Latch::Scratch(KU)),
    bus_in(Romc::DrivePc1Low, Latch::Scratch(KL)),
];
const LR_P_K: &[Step] = &[
    bus_out(Romc::LoadPc1High, Drive::Scratch(KU)),
    bus_out(Romc::LoadPc1Low, Drive::Scratch(KL)),
];
const PK: &[Step] = &[
    bus_out(Romc::CallLow, Drive::Scratch(KL)),
    bus_out(Romc::LoadPc0High, Drive::Scratch(KU)),
];
const LR_P0_Q: &[Step] = &[
    bus_out(Romc::LoadPc0Low, Drive::Scratch(QL)),
    bus_out(Romc::LoadPc0High, Drive::Scratch(QU)),
];
const LR_Q_DC: &[Step] = &[
    bus_in(Romc::DriveDc0High, Latch::Scratch(QU)),
    bus_in(Romc::DriveDc0Low, Latch::Scratch(QL)),
];
const LR_DC_Q: &[Step] = &[
    bus_out(Romc::LoadDc0High, Drive::Scratch(QU)),
    bus_out(Romc::LoadDc0Low, Drive::Scratch(QL)),
];
const LR_DC_H: &[Step] = &[
    bus_out(Romc::LoadDc0High, Drive::Scratch(HU)),
    bus_out(Romc::LoadDc0Low, Drive::Scratch(HL)),
];
const LR_H_DC: &[Step] = &[
    bus_in(Romc::DriveDc0High, Latch::Scratch(HU)),
    bus_in(Romc::DriveDc0Low, Latch::Scratch(HL)),
];
const LM: &[Step] = &[bus_in(Romc::ReadData, Latch::A)];
const ST: &[Step] = &[bus_out(Romc::WriteData, Drive::A)];
const INTERNAL: &[Step] = &[internal(Latch::Execute)];
const POP: &[Step] = &[short(Romc::ReturnAddress, Drive::None, Latch::None)];
const LI: &[Step] = &[bus_in(Romc::FetchOperand, Latch::A)];
const IMMEDIATE: &[Step] = &[bus_in(Romc::FetchOperand, Latch::Operand)];
const IN: &[Step] = &[
    bus_in(Romc::FetchOperand, Latch::PortAddress),
    bus_in(Romc::PortRead, Latch::Input),
];
const OUT: &[Step] = &[
    bus_in(Romc::FetchOperand, Latch::PortAddress),
    long(Romc::PortWrite, Drive::A, Latch::Output),
];
const PI: &[Step] = &[
    bus_in(Romc::FetchOperand, Latch::A),
    short(Romc::SaveNextAddress, Drive::None, Latch::None),
    bus_in(Romc::FetchPc0Low, Latch::None),
    bus_out(Romc::LoadPc0High, Drive::A),
];
const JMP: &[Step] = &[
    bus_in(Romc::FetchOperand, Latch::A),
    bus_in(Romc::FetchPc0Low, Latch::None),
    bus_out(Romc::LoadPc0High, Drive::A),
];
const DCI: &[Step] = &[
    bus_in(Romc::FetchDc0High, Latch::None),
    short(Romc::FetchOperand, Drive::None, Latch::None),
    bus_in(Romc::FetchDc0Low, Latch::None),
    short(Romc::FetchOperand, Drive::None, Latch::None),
];
const XDC: &[Step] = &[short(Romc::SwapDataCounters, Drive::None, Latch::None)];
const MEMORY: &[Step] = &[bus_in(Romc::ReadData, Latch::Operand)];
const ADC: &[Step] = &[bus_out(Romc::AddToDc0, Drive::A)];
/// The second cycle is replaced by [`BRANCH_NOT_TAKEN`] when the test fails.
const BRANCH: &[Step] = &[
    internal(Latch::None),
    bus_in(Romc::BranchRelative, Latch::None),
];
/// `BR7` has no test cycle.
const BR7: &[Step] = &[bus_in(Romc::BranchRelative, Latch::None)];
const INS: &[Step] = &[
    bus_out(Romc::Idle, Drive::Port),
    bus_in(Romc::PortRead, Latch::Input),
];
const OUTS: &[Step] = &[
    bus_out(Romc::Idle, Drive::Port),
    bus_out(Romc::PortWrite, Drive::A),
];

/// The cycle that skips the displacement byte of a branch that is not taken.
pub(crate) const BRANCH_NOT_TAKEN: Step = short(Romc::FetchOperand, Drive::None, Latch::None);

/// Reset (§6.4): one idle cycle, then ROMC 08 with zero on the bus.
pub(crate) const RESET: &[Step] = &[internal(Latch::None), bus_out(Romc::Reset, Drive::Zero)];

/// Interrupt acknowledge (§6.1), after the freeze cycle (ROMC 10) that takes
/// the place of the fetch: idle, vector low, vector high. The interrupt
/// control bit clears in the last of these cycles.
pub(crate) const INTERRUPT: &[Step] = &[
    long(Romc::Idle, Drive::None, Latch::None),
    bus_in(Romc::InterruptVectorLow, Latch::None),
    bus_in(Romc::InterruptVectorHigh, Latch::Execute),
];

/// The cycles of an instruction before its closing fetch.
pub(crate) const fn steps(op: Op) -> &'static [Step] {
    match op {
        Op::LrKP => LR_K_P,
        Op::LrPK => LR_P_K,
        Op::Pk => PK,
        Op::LrP0Q => LR_P0_Q,
        Op::LrQDc => LR_Q_DC,
        Op::LrDcQ => LR_DC_Q,
        Op::LrDcH => LR_DC_H,
        Op::LrHDc => LR_H_DC,
        Op::Lm => LM,
        Op::St => ST,
        Op::Di | Op::Ei | Op::LrWJ | Op::Asd(_) | Op::Ins(0 | 1) | Op::Outs(0 | 1) => INTERNAL,
        Op::Pop => POP,
        Op::Li => LI,
        Op::Ni | Op::Oi | Op::Xi | Op::Ai | Op::Ci => IMMEDIATE,
        Op::In => IN,
        Op::Out => OUT,
        Op::Pi => PI,
        Op::Jmp => JMP,
        Op::Dci => DCI,
        Op::Xdc => XDC,
        Op::Am | Op::Amd | Op::Nm | Op::Om | Op::Xm | Op::Cm => MEMORY,
        Op::Adc => ADC,
        Op::Bt(_) | Op::Bf(_) => BRANCH,
        Op::Br7 => BR7,
        Op::Ins(_) => INS,
        Op::Outs(_) => OUTS,
        _ => NONE,
    }
}

/// Length of the closing fetch: long for `DS`, short for everything else.
pub(crate) const fn fetch_length(op: Op) -> CycleLength {
    if matches!(op, Op::Ds(_)) {
        CycleLength::Long
    } else {
        CycleLength::Short
    }
}
