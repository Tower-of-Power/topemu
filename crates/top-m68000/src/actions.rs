// SPDX-License-Identifier: MPL-2.0
// Exhaustive binding of the generated action names to hand-written operations.
// Keep one arm per action so the validator can hash continuation revisions.
#![allow(
    clippy::cast_possible_truncation,
    clippy::match_same_arms,
    clippy::too_many_lines
)]

use crate::alu::Op;
use crate::execute::{
    ArithmeticDirection, BitStep, BranchStep, ChkStep, CmpmStep, ControlEaStep, DbccStep,
    EaReadStep, ExceptionVector, ExtendStep, ImmediateStep, LinkStep, MoveExtension, MoveStep,
    MovemStep, MovepStep, ResetVectorStep, ReturnStep, StatusImmediateStep, TasStep, UnlkStep,
};
use crate::{Act, Cond, Entry, Scalars, Size, Uop};

impl Scalars {
    pub(crate) fn dispatch(&mut self, act: Act, entry: &Entry, uop: Uop) -> Cond {
        match act {
            // tablegen: AbcdPreStep1Idle
            Act::AbcdPreStep1Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Abcd, true)
            }
            // tablegen: AbcdPreStep2ReadByte
            Act::AbcdPreStep2ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Abcd, true)
            }
            // tablegen: AbcdPreStep3ReadByte
            Act::AbcdPreStep3ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Abcd, true)
            }
            // tablegen: AbcdPreStep4Fetch
            Act::AbcdPreStep4Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Abcd, true)
            }
            // tablegen: AbcdPreStep5WriteByte
            Act::AbcdPreStep5WriteByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Abcd, true)
            }
            // tablegen: AbcdRegStep1Fetch
            Act::AbcdRegStep1Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Abcd, false)
            }
            // tablegen: AbcdRegStep2Idle
            Act::AbcdRegStep2Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Abcd, false)
            }
            // tablegen: AddFromDnStep1Fetch
            Act::AddFromDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::FromDn)
            }
            // tablegen: AddFromDnStep2WriteByte
            Act::AddFromDnStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::FromDn)
            }
            // tablegen: AddFromDnStep2WriteLow
            Act::AddFromDnStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::FromDn)
            }
            // tablegen: AddFromDnStep2WriteWord
            Act::AddFromDnStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::FromDn)
            }
            // tablegen: AddFromDnStep3WriteHigh
            Act::AddFromDnStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::FromDn)
            }
            // tablegen: AddToDnStep1Fetch
            Act::AddToDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::ToDn)
            }
            // tablegen: AddToDnStep2Idle
            Act::AddToDnStep2Idle => Cond::Next,
            // tablegen: AddToDnStep3Idle
            Act::AddToDnStep3Idle => Cond::Next,
            // tablegen: AddaStep1Fetch
            Act::AddaStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Address)
            }
            // tablegen: AddaStep2Idle
            Act::AddaStep2Idle => Cond::Next,
            // tablegen: AddaStep3Idle
            Act::AddaStep3Idle => Cond::Next,
            // tablegen: AddiStep1Fetch
            Act::AddiStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::Add),
            // tablegen: AddiStep2Fetch
            Act::AddiStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Add),
            // tablegen: AddiStep2Idle
            Act::AddiStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Add),
            // tablegen: AddiStep2ReadByte
            Act::AddiStep2ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Add),
            // tablegen: AddiStep2ReadWord
            Act::AddiStep2ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Add),
            // tablegen: AddiStep3Fetch
            Act::AddiStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Add),
            // tablegen: AddiStep3Idle
            Act::AddiStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Add),
            // tablegen: AddiStep3ReadByte
            Act::AddiStep3ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Add),
            // tablegen: AddiStep3ReadHigh
            Act::AddiStep3ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Add),
            // tablegen: AddiStep3ReadWord
            Act::AddiStep3ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Add),
            // tablegen: AddiStep4Fetch
            Act::AddiStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4Idle
            Act::AddiStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4ReadByte
            Act::AddiStep4ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4ReadHigh
            Act::AddiStep4ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4ReadLow
            Act::AddiStep4ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4ReadWord
            Act::AddiStep4ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4WriteByte
            Act::AddiStep4WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep4WriteWord
            Act::AddiStep4WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Add),
            // tablegen: AddiStep5Fetch
            Act::AddiStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep5Idle
            Act::AddiStep5Idle => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep5ReadHigh
            Act::AddiStep5ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep5ReadLow
            Act::AddiStep5ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep5WriteByte
            Act::AddiStep5WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep5WriteWord
            Act::AddiStep5WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Add),
            // tablegen: AddiStep6Fetch
            Act::AddiStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Add),
            // tablegen: AddiStep6ReadLow
            Act::AddiStep6ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Add),
            // tablegen: AddiStep6WriteByte
            Act::AddiStep6WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Add),
            // tablegen: AddiStep6WriteLow
            Act::AddiStep6WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Add),
            // tablegen: AddiStep6WriteWord
            Act::AddiStep6WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Add),
            // tablegen: AddiStep7Fetch
            Act::AddiStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Add),
            // tablegen: AddiStep7WriteHigh
            Act::AddiStep7WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Add),
            // tablegen: AddiStep7WriteLow
            Act::AddiStep7WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Add),
            // tablegen: AddiStep8WriteHigh
            Act::AddiStep8WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Add),
            // tablegen: AddiStep8WriteLow
            Act::AddiStep8WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Add),
            // tablegen: AddiStep9WriteHigh
            Act::AddiStep9WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S9, Op::Add),
            // tablegen: AddqStep1Fetch
            Act::AddqStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Quick)
            }
            // tablegen: AddqStep2Idle
            Act::AddqStep2Idle => Cond::Next,
            // tablegen: AddqStep2WriteByte
            Act::AddqStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Quick)
            }
            // tablegen: AddqStep2WriteLow
            Act::AddqStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Quick)
            }
            // tablegen: AddqStep2WriteWord
            Act::AddqStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Quick)
            }
            // tablegen: AddqStep3Idle
            Act::AddqStep3Idle => Cond::Next,
            // tablegen: AddqStep3WriteHigh
            Act::AddqStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Add, ArithmeticDirection::Quick)
            }
            // tablegen: AddressAbsLExtension1Fetch
            Act::AddressAbsLExtension1Fetch => self.move_extension(entry, MoveExtension::S1),
            // tablegen: AddressAbsLExtension2Fetch
            Act::AddressAbsLExtension2Fetch => self.move_extension(entry, MoveExtension::S2),
            // tablegen: AddressAbsLInterleavedExtension1Fetch
            Act::AddressAbsLInterleavedExtension1Fetch => {
                self.move_extension(entry, MoveExtension::S1)
            }
            // tablegen: AddressAbsWExtension1Fetch
            Act::AddressAbsWExtension1Fetch => self.move_extension(entry, MoveExtension::S1),
            // tablegen: AddressDispExtension1Fetch
            Act::AddressDispExtension1Fetch => self.move_extension(entry, MoveExtension::S1),
            // tablegen: AddressIdxExtension2Fetch
            Act::AddressIdxExtension2Fetch => self.move_extension(entry, MoveExtension::S1),
            // tablegen: AddressIdxIndexIdle1Idle
            Act::AddressIdxIndexIdle1Idle => Cond::Next,
            // tablegen: AddxPreStep1Idle
            Act::AddxPreStep1Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Addx, true)
            }
            // tablegen: AddxPreStep2ReadByte
            Act::AddxPreStep2ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Addx, true)
            }
            // tablegen: AddxPreStep2ReadLow
            Act::AddxPreStep2ReadLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Addx, true)
            }
            // tablegen: AddxPreStep2ReadWord
            Act::AddxPreStep2ReadWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Addx, true)
            }
            // tablegen: AddxPreStep3ReadByte
            Act::AddxPreStep3ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Addx, true)
            }
            // tablegen: AddxPreStep3ReadHigh
            Act::AddxPreStep3ReadHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Addx, true)
            }
            // tablegen: AddxPreStep3ReadWord
            Act::AddxPreStep3ReadWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Addx, true)
            }
            // tablegen: AddxPreStep4Fetch
            Act::AddxPreStep4Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Addx, true)
            }
            // tablegen: AddxPreStep4ReadLow
            Act::AddxPreStep4ReadLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Addx, true)
            }
            // tablegen: AddxPreStep5ReadHigh
            Act::AddxPreStep5ReadHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Addx, true)
            }
            // tablegen: AddxPreStep5WriteByte
            Act::AddxPreStep5WriteByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Addx, true)
            }
            // tablegen: AddxPreStep5WriteWord
            Act::AddxPreStep5WriteWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Addx, true)
            }
            // tablegen: AddxPreStep6WriteLow
            Act::AddxPreStep6WriteLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S6, Op::Addx, true)
            }
            // tablegen: AddxPreStep7Fetch
            Act::AddxPreStep7Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S7, Op::Addx, true)
            }
            // tablegen: AddxPreStep8WriteHigh
            Act::AddxPreStep8WriteHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S8, Op::Addx, true)
            }
            // tablegen: AddxRegStep1Fetch
            Act::AddxRegStep1Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Addx, false)
            }
            // tablegen: AddxRegStep2Idle
            Act::AddxRegStep2Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Addx, false)
            }
            // tablegen: AddxRegStep3Idle
            Act::AddxRegStep3Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Addx, false)
            }
            // tablegen: AndFromDnStep1Fetch
            Act::AndFromDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::FromDn)
            }
            // tablegen: AndFromDnStep2WriteByte
            Act::AndFromDnStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::FromDn)
            }
            // tablegen: AndFromDnStep2WriteLow
            Act::AndFromDnStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::FromDn)
            }
            // tablegen: AndFromDnStep2WriteWord
            Act::AndFromDnStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::FromDn)
            }
            // tablegen: AndFromDnStep3WriteHigh
            Act::AndFromDnStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::FromDn)
            }
            // tablegen: AndToDnStep1Fetch
            Act::AndToDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::And, ArithmeticDirection::ToDn)
            }
            // tablegen: AndToDnStep2Idle
            Act::AndToDnStep2Idle => Cond::Next,
            // tablegen: AndToDnStep3Idle
            Act::AndToDnStep3Idle => Cond::Next,
            // tablegen: AndiCcrStep1Fetch
            Act::AndiCcrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::And, false),
            // tablegen: AndiCcrStep2Idle
            Act::AndiCcrStep2Idle => Cond::Next,
            // tablegen: AndiCcrStep3Idle
            Act::AndiCcrStep3Idle => Cond::Next,
            // tablegen: AndiCcrStep4Idle
            Act::AndiCcrStep4Idle => Cond::Next,
            // tablegen: AndiCcrStep5Idle
            Act::AndiCcrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::And, false),
            // tablegen: AndiCcrStep6Fetch
            Act::AndiCcrStep6Fetch => Cond::Next,
            // tablegen: AndiCcrStep7Fetch
            Act::AndiCcrStep7Fetch => Cond::Next,
            // tablegen: AndiSrStep1Fetch
            Act::AndiSrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::And, true),
            // tablegen: AndiSrStep2Idle
            Act::AndiSrStep2Idle => Cond::Next,
            // tablegen: AndiSrStep3Idle
            Act::AndiSrStep3Idle => Cond::Next,
            // tablegen: AndiSrStep4Idle
            Act::AndiSrStep4Idle => Cond::Next,
            // tablegen: AndiSrStep5Idle
            Act::AndiSrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::And, true),
            // tablegen: AndiSrStep6Fetch
            Act::AndiSrStep6Fetch => Cond::Next,
            // tablegen: AndiSrStep7Fetch
            Act::AndiSrStep7Fetch => Cond::Next,
            // tablegen: AndiStep1Fetch
            Act::AndiStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::And),
            // tablegen: AndiStep2Fetch
            Act::AndiStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::And),
            // tablegen: AndiStep2Idle
            Act::AndiStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::And),
            // tablegen: AndiStep2ReadByte
            Act::AndiStep2ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::And),
            // tablegen: AndiStep2ReadWord
            Act::AndiStep2ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::And),
            // tablegen: AndiStep3Fetch
            Act::AndiStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::And),
            // tablegen: AndiStep3Idle
            Act::AndiStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::And),
            // tablegen: AndiStep3ReadByte
            Act::AndiStep3ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::And),
            // tablegen: AndiStep3ReadHigh
            Act::AndiStep3ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::And),
            // tablegen: AndiStep3ReadWord
            Act::AndiStep3ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::And),
            // tablegen: AndiStep4Fetch
            Act::AndiStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4Idle
            Act::AndiStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4ReadByte
            Act::AndiStep4ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4ReadHigh
            Act::AndiStep4ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4ReadLow
            Act::AndiStep4ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4ReadWord
            Act::AndiStep4ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4WriteByte
            Act::AndiStep4WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep4WriteWord
            Act::AndiStep4WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::And),
            // tablegen: AndiStep5Fetch
            Act::AndiStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep5Idle
            Act::AndiStep5Idle => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep5ReadHigh
            Act::AndiStep5ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep5ReadLow
            Act::AndiStep5ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep5WriteByte
            Act::AndiStep5WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep5WriteWord
            Act::AndiStep5WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::And),
            // tablegen: AndiStep6Fetch
            Act::AndiStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::And),
            // tablegen: AndiStep6ReadLow
            Act::AndiStep6ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::And),
            // tablegen: AndiStep6WriteByte
            Act::AndiStep6WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::And),
            // tablegen: AndiStep6WriteLow
            Act::AndiStep6WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::And),
            // tablegen: AndiStep6WriteWord
            Act::AndiStep6WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::And),
            // tablegen: AndiStep7Fetch
            Act::AndiStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::And),
            // tablegen: AndiStep7WriteHigh
            Act::AndiStep7WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::And),
            // tablegen: AndiStep7WriteLow
            Act::AndiStep7WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::And),
            // tablegen: AndiStep8WriteHigh
            Act::AndiStep8WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::And),
            // tablegen: AndiStep8WriteLow
            Act::AndiStep8WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::And),
            // tablegen: AndiStep9WriteHigh
            Act::AndiStep9WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S9, Op::And),
            // tablegen: AslImmIterationIdleSelectCountMoreCountDone
            Act::AslImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: AslImmStep1Fetch
            Act::AslImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: AslImmStep2Idle
            Act::AslImmStep2Idle => Cond::Next,
            // tablegen: AslImmStep3Idle
            Act::AslImmStep3Idle => Cond::Next,
            // tablegen: AslMemStep1Fetch
            Act::AslMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: AslMemStep2WriteWord
            Act::AslMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: AslRegIterationIdleSelectCountMoreCountDone
            Act::AslRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: AslRegStep1Fetch
            Act::AslRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: AslRegStep2Idle
            Act::AslRegStep2Idle => Cond::Next,
            // tablegen: AslRegStep2IdleSelectCountEnterCountSkip
            Act::AslRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: AslRegStep3IdleSelectCountEnterCountSkip
            Act::AslRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: AsrImmIterationIdleSelectCountMoreCountDone
            Act::AsrImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: AsrImmStep1Fetch
            Act::AsrImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: AsrImmStep2Idle
            Act::AsrImmStep2Idle => Cond::Next,
            // tablegen: AsrImmStep3Idle
            Act::AsrImmStep3Idle => Cond::Next,
            // tablegen: AsrMemStep1Fetch
            Act::AsrMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: AsrMemStep2WriteWord
            Act::AsrMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: AsrRegIterationIdleSelectCountMoreCountDone
            Act::AsrRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: AsrRegStep1Fetch
            Act::AsrRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: AsrRegStep2Idle
            Act::AsrRegStep2Idle => Cond::Next,
            // tablegen: AsrRegStep2IdleSelectCountEnterCountSkip
            Act::AsrRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: AsrRegStep3IdleSelectCountEnterCountSkip
            Act::AsrRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: BccStep1IdleSelectFallthroughTaken
            Act::BccStep1IdleSelectFallthroughTaken => {
                self.branch(entry.size, uop.kind, true, BranchStep::S1)
            }
            // tablegen: BccStep2Fetch
            Act::BccStep2Fetch => Cond::Next,
            // tablegen: BccStep2Idle
            Act::BccStep2Idle => Cond::Next,
            // tablegen: BccStep3Fetch
            Act::BccStep3Fetch => Cond::Next,
            // tablegen: BccStep4Fetch
            Act::BccStep4Fetch => Cond::Next,
            // tablegen: BchgImmStep1Fetch
            Act::BchgImmStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, true, false),
            // tablegen: BchgImmStep2Fetch
            Act::BchgImmStep2Fetch => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BchgImmStep2FetchSelectBitAtLeast16BitBelow16
            Act::BchgImmStep2FetchSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S2, true, true)
            }
            // tablegen: BchgImmStep2Idle
            Act::BchgImmStep2Idle => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BchgImmStep2ReadByte
            Act::BchgImmStep2ReadByte => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BchgImmStep3Fetch
            Act::BchgImmStep3Fetch => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BchgImmStep3Idle
            Act::BchgImmStep3Idle => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BchgImmStep3ReadByte
            Act::BchgImmStep3ReadByte => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BchgImmStep4Fetch
            Act::BchgImmStep4Fetch => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BchgImmStep4Idle
            Act::BchgImmStep4Idle => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BchgImmStep4ReadByte
            Act::BchgImmStep4ReadByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BchgImmStep4WriteByte
            Act::BchgImmStep4WriteByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BchgImmStep5Fetch
            Act::BchgImmStep5Fetch => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BchgImmStep5WriteByte
            Act::BchgImmStep5WriteByte => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BchgImmStep6WriteByte
            Act::BchgImmStep6WriteByte => self.bit(entry, uop.kind, BitStep::S6, true, false),
            // tablegen: BchgRegStep1Fetch
            Act::BchgRegStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, false, false),
            // tablegen: BchgRegStep1FetchSelectBitAtLeast16BitBelow16
            Act::BchgRegStep1FetchSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S1, false, true)
            }
            // tablegen: BchgRegStep2Idle
            Act::BchgRegStep2Idle => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: BchgRegStep2WriteByte
            Act::BchgRegStep2WriteByte => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: BchgRegStep3Idle
            Act::BchgRegStep3Idle => self.bit(entry, uop.kind, BitStep::S3, false, false),
            // tablegen: BclrImmStep1Fetch
            Act::BclrImmStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, true, false),
            // tablegen: BclrImmStep2Fetch
            Act::BclrImmStep2Fetch => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BclrImmStep2Idle
            Act::BclrImmStep2Idle => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BclrImmStep2ReadByte
            Act::BclrImmStep2ReadByte => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BclrImmStep3Fetch
            Act::BclrImmStep3Fetch => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BclrImmStep3IdleSelectBitAtLeast16BitBelow16
            Act::BclrImmStep3IdleSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S3, true, true)
            }
            // tablegen: BclrImmStep3ReadByte
            Act::BclrImmStep3ReadByte => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BclrImmStep4Fetch
            Act::BclrImmStep4Fetch => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BclrImmStep4Idle
            Act::BclrImmStep4Idle => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BclrImmStep4ReadByte
            Act::BclrImmStep4ReadByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BclrImmStep4WriteByte
            Act::BclrImmStep4WriteByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BclrImmStep5Fetch
            Act::BclrImmStep5Fetch => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BclrImmStep5Idle
            Act::BclrImmStep5Idle => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BclrImmStep5WriteByte
            Act::BclrImmStep5WriteByte => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BclrImmStep6WriteByte
            Act::BclrImmStep6WriteByte => self.bit(entry, uop.kind, BitStep::S6, true, false),
            // tablegen: BclrRegStep1Fetch
            Act::BclrRegStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, false, false),
            // tablegen: BclrRegStep2IdleSelectBitAtLeast16BitBelow16
            Act::BclrRegStep2IdleSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S2, false, true)
            }
            // tablegen: BclrRegStep2WriteByte
            Act::BclrRegStep2WriteByte => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: BclrRegStep3Idle
            Act::BclrRegStep3Idle => self.bit(entry, uop.kind, BitStep::S3, false, false),
            // tablegen: BclrRegStep4Idle
            Act::BclrRegStep4Idle => self.bit(entry, uop.kind, BitStep::S4, false, false),
            // tablegen: BraStep1Idle
            Act::BraStep1Idle => self.branch(entry.size, uop.kind, false, BranchStep::S1),
            // tablegen: BraStep2Fetch
            Act::BraStep2Fetch => Cond::Next,
            // tablegen: BraStep3Fetch
            Act::BraStep3Fetch => Cond::Next,
            // tablegen: BsetImmStep1Fetch
            Act::BsetImmStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, true, false),
            // tablegen: BsetImmStep2Fetch
            Act::BsetImmStep2Fetch => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BsetImmStep2FetchSelectBitAtLeast16BitBelow16
            Act::BsetImmStep2FetchSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S2, true, true)
            }
            // tablegen: BsetImmStep2Idle
            Act::BsetImmStep2Idle => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BsetImmStep2ReadByte
            Act::BsetImmStep2ReadByte => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BsetImmStep3Fetch
            Act::BsetImmStep3Fetch => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BsetImmStep3Idle
            Act::BsetImmStep3Idle => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BsetImmStep3ReadByte
            Act::BsetImmStep3ReadByte => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BsetImmStep4Fetch
            Act::BsetImmStep4Fetch => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BsetImmStep4Idle
            Act::BsetImmStep4Idle => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BsetImmStep4ReadByte
            Act::BsetImmStep4ReadByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BsetImmStep4WriteByte
            Act::BsetImmStep4WriteByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BsetImmStep5Fetch
            Act::BsetImmStep5Fetch => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BsetImmStep5WriteByte
            Act::BsetImmStep5WriteByte => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BsetImmStep6WriteByte
            Act::BsetImmStep6WriteByte => self.bit(entry, uop.kind, BitStep::S6, true, false),
            // tablegen: BsetRegStep1Fetch
            Act::BsetRegStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, false, false),
            // tablegen: BsetRegStep1FetchSelectBitAtLeast16BitBelow16
            Act::BsetRegStep1FetchSelectBitAtLeast16BitBelow16 => {
                self.bit(entry, uop.kind, BitStep::S1, false, true)
            }
            // tablegen: BsetRegStep2Idle
            Act::BsetRegStep2Idle => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: BsetRegStep2WriteByte
            Act::BsetRegStep2WriteByte => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: BsetRegStep3Idle
            Act::BsetRegStep3Idle => self.bit(entry, uop.kind, BitStep::S3, false, false),
            // tablegen: BsrStep1Idle
            Act::BsrStep1Idle => self.branch(entry.size, uop.kind, false, BranchStep::S1),
            // tablegen: BsrStep2WriteHigh
            Act::BsrStep2WriteHigh => self.branch(entry.size, uop.kind, false, BranchStep::S2),
            // tablegen: BsrStep3WriteLow
            Act::BsrStep3WriteLow => self.branch(entry.size, uop.kind, false, BranchStep::S3),
            // tablegen: BsrStep4Fetch
            Act::BsrStep4Fetch => Cond::Next,
            // tablegen: BsrStep5Fetch
            Act::BsrStep5Fetch => Cond::Next,
            // tablegen: BtstImmStep1Fetch
            Act::BtstImmStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, true, false),
            // tablegen: BtstImmStep2Fetch
            Act::BtstImmStep2Fetch => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BtstImmStep2Idle
            Act::BtstImmStep2Idle => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BtstImmStep2ReadByte
            Act::BtstImmStep2ReadByte => self.bit(entry, uop.kind, BitStep::S2, true, false),
            // tablegen: BtstImmStep3Fetch
            Act::BtstImmStep3Fetch => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BtstImmStep3Idle
            Act::BtstImmStep3Idle => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BtstImmStep3ProgramByte
            Act::BtstImmStep3ProgramByte => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BtstImmStep3ReadByte
            Act::BtstImmStep3ReadByte => self.bit(entry, uop.kind, BitStep::S3, true, false),
            // tablegen: BtstImmStep4Fetch
            Act::BtstImmStep4Fetch => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BtstImmStep4ProgramByte
            Act::BtstImmStep4ProgramByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BtstImmStep4ReadByte
            Act::BtstImmStep4ReadByte => self.bit(entry, uop.kind, BitStep::S4, true, false),
            // tablegen: BtstImmStep5Fetch
            Act::BtstImmStep5Fetch => self.bit(entry, uop.kind, BitStep::S5, true, false),
            // tablegen: BtstRegStep1Fetch
            Act::BtstRegStep1Fetch => self.bit(entry, uop.kind, BitStep::S1, false, false),
            // tablegen: BtstRegStep2Idle
            Act::BtstRegStep2Idle => self.bit(entry, uop.kind, BitStep::S2, false, false),
            // tablegen: ChkStep10Fetch
            Act::ChkStep10Fetch => Cond::Next,
            // tablegen: ChkStep10VectorLow
            Act::ChkStep10VectorLow => self.vector_word(false),
            // tablegen: ChkStep11Fetch
            Act::ChkStep11Fetch => Cond::Next,
            // tablegen: ChkStep11Idle
            Act::ChkStep11Idle => Cond::Next,
            // tablegen: ChkStep12Fetch
            Act::ChkStep12Fetch => Cond::Next,
            // tablegen: ChkStep12Idle
            Act::ChkStep12Idle => Cond::Next,
            // tablegen: ChkStep13Fetch
            Act::ChkStep13Fetch => Cond::Next,
            // tablegen: ChkStep1Idle
            Act::ChkStep1Idle => self.chk(entry, ChkStep::S1),
            // tablegen: ChkStep2IdleSelectChkNegativeOrInRangeChkUpper
            Act::ChkStep2IdleSelectChkNegativeOrInRangeChkUpper => self.chk(entry, ChkStep::S2),
            // tablegen: ChkStep3Idle
            Act::ChkStep3Idle => {
                if self.exception {
                    Cond::Next
                } else {
                    self.chk_trap()
                }
            }
            // tablegen: ChkStep3IdleSelectChkNegativeInRange
            Act::ChkStep3IdleSelectChkNegativeInRange => self.chk(entry, ChkStep::S3),
            // tablegen: ChkStep4Fetch
            Act::ChkStep4Fetch => Cond::Next,
            // tablegen: ChkStep4Idle
            Act::ChkStep4Idle => {
                if self.exception {
                    Cond::Next
                } else {
                    self.chk_trap()
                }
            }
            // tablegen: ChkStep5FramePcLow
            Act::ChkStep5FramePcLow => self.frame(uop.kind),
            // tablegen: ChkStep5Idle
            Act::ChkStep5Idle => Cond::Next,
            // tablegen: ChkStep6FramePcLow
            Act::ChkStep6FramePcLow => self.frame(uop.kind),
            // tablegen: ChkStep6FrameSr
            Act::ChkStep6FrameSr => self.frame(uop.kind),
            // tablegen: ChkStep7FramePcHigh
            Act::ChkStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: ChkStep7FrameSr
            Act::ChkStep7FrameSr => self.frame(uop.kind),
            // tablegen: ChkStep8FramePcHigh
            Act::ChkStep8FramePcHigh => self.frame(uop.kind),
            // tablegen: ChkStep8VectorHigh
            Act::ChkStep8VectorHigh => self.vector_word(true),
            // tablegen: ChkStep9VectorHigh
            Act::ChkStep9VectorHigh => self.vector_word(true),
            // tablegen: ChkStep9VectorLow
            Act::ChkStep9VectorLow => self.vector_word(false),
            // tablegen: ClrStep1Fetch
            Act::ClrStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Clr, ArithmeticDirection::Unary)
            }
            // tablegen: ClrStep2Idle
            Act::ClrStep2Idle => Cond::Next,
            // tablegen: ClrStep2WriteByte
            Act::ClrStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Clr, ArithmeticDirection::Unary)
            }
            // tablegen: ClrStep2WriteLow
            Act::ClrStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Clr, ArithmeticDirection::Unary)
            }
            // tablegen: ClrStep2WriteWord
            Act::ClrStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Clr, ArithmeticDirection::Unary)
            }
            // tablegen: ClrStep3WriteHigh
            Act::ClrStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Clr, ArithmeticDirection::Unary)
            }
            // tablegen: CmpToDnStep1Fetch
            Act::CmpToDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Compare, ArithmeticDirection::ToDn)
            }
            // tablegen: CmpToDnStep2Idle
            Act::CmpToDnStep2Idle => Cond::Next,
            // tablegen: CmpaStep1Fetch
            Act::CmpaStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Compare, ArithmeticDirection::Address)
            }
            // tablegen: CmpaStep2Idle
            Act::CmpaStep2Idle => Cond::Next,
            // tablegen: CmpiStep1Fetch
            Act::CmpiStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::Compare),
            // tablegen: CmpiStep2Fetch
            Act::CmpiStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Compare),
            // tablegen: CmpiStep2Idle
            Act::CmpiStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Compare),
            // tablegen: CmpiStep2ReadByte
            Act::CmpiStep2ReadByte => {
                self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Compare)
            }
            // tablegen: CmpiStep2ReadWord
            Act::CmpiStep2ReadWord => {
                self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Compare)
            }
            // tablegen: CmpiStep3Fetch
            Act::CmpiStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Compare),
            // tablegen: CmpiStep3Idle
            Act::CmpiStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Compare),
            // tablegen: CmpiStep3ReadByte
            Act::CmpiStep3ReadByte => {
                self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Compare)
            }
            // tablegen: CmpiStep3ReadHigh
            Act::CmpiStep3ReadHigh => {
                self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Compare)
            }
            // tablegen: CmpiStep3ReadWord
            Act::CmpiStep3ReadWord => {
                self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Compare)
            }
            // tablegen: CmpiStep4Fetch
            Act::CmpiStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare),
            // tablegen: CmpiStep4Idle
            Act::CmpiStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare),
            // tablegen: CmpiStep4ReadByte
            Act::CmpiStep4ReadByte => {
                self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare)
            }
            // tablegen: CmpiStep4ReadHigh
            Act::CmpiStep4ReadHigh => {
                self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare)
            }
            // tablegen: CmpiStep4ReadLow
            Act::CmpiStep4ReadLow => {
                self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare)
            }
            // tablegen: CmpiStep4ReadWord
            Act::CmpiStep4ReadWord => {
                self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Compare)
            }
            // tablegen: CmpiStep5Fetch
            Act::CmpiStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Compare),
            // tablegen: CmpiStep5ReadHigh
            Act::CmpiStep5ReadHigh => {
                self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Compare)
            }
            // tablegen: CmpiStep5ReadLow
            Act::CmpiStep5ReadLow => {
                self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Compare)
            }
            // tablegen: CmpiStep6Fetch
            Act::CmpiStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Compare),
            // tablegen: CmpiStep6ReadLow
            Act::CmpiStep6ReadLow => {
                self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Compare)
            }
            // tablegen: CmpiStep7Fetch
            Act::CmpiStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Compare),
            // tablegen: CmpmStep1ReadByte
            Act::CmpmStep1ReadByte => self.cmpm(entry.size, uop.kind, CmpmStep::S1),
            // tablegen: CmpmStep1ReadHigh
            Act::CmpmStep1ReadHigh => self.cmpm(entry.size, uop.kind, CmpmStep::S1),
            // tablegen: CmpmStep1ReadWord
            Act::CmpmStep1ReadWord => self.cmpm(entry.size, uop.kind, CmpmStep::S1),
            // tablegen: CmpmStep2ReadByte
            Act::CmpmStep2ReadByte => self.cmpm(entry.size, uop.kind, CmpmStep::S2),
            // tablegen: CmpmStep2ReadLow
            Act::CmpmStep2ReadLow => self.cmpm(entry.size, uop.kind, CmpmStep::S2),
            // tablegen: CmpmStep2ReadWord
            Act::CmpmStep2ReadWord => self.cmpm(entry.size, uop.kind, CmpmStep::S2),
            // tablegen: CmpmStep3Fetch
            Act::CmpmStep3Fetch => self.cmpm(entry.size, uop.kind, CmpmStep::S3),
            // tablegen: CmpmStep3ReadHigh
            Act::CmpmStep3ReadHigh => self.cmpm(entry.size, uop.kind, CmpmStep::S3),
            // tablegen: CmpmStep4ReadLow
            Act::CmpmStep4ReadLow => self.cmpm(entry.size, uop.kind, CmpmStep::S4),
            // tablegen: CmpmStep5Fetch
            Act::CmpmStep5Fetch => self.cmpm(entry.size, uop.kind, CmpmStep::S5),
            // tablegen: DbccStep1IdleSelectConditionExpiredBranch
            Act::DbccStep1IdleSelectConditionExpiredBranch => self.dbcc(DbccStep::S1, uop),
            // tablegen: DbccStep2Fetch
            Act::DbccStep2Fetch => self.dbcc(DbccStep::S2, uop),
            // tablegen: DbccStep2Idle
            Act::DbccStep2Idle => self.dbcc(DbccStep::S2, uop),
            // tablegen: DbccStep3Fetch
            Act::DbccStep3Fetch => self.dbcc(DbccStep::S3, uop),
            // tablegen: DbccStep4Fetch
            Act::DbccStep4Fetch => self.dbcc(DbccStep::S4, uop),
            // tablegen: DecodeTrapV
            Act::DecodeTrapV => {
                if self.overflow_set() {
                    Cond::TrapV
                } else {
                    Cond::OverflowClear
                }
            }
            // tablegen: DivsIterationIdleSelectCountMoreCountDone
            Act::DivsIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: DivsStep10Fetch
            Act::DivsStep10Fetch => Cond::Next,
            // tablegen: DivsStep11Idle
            Act::DivsStep11Idle => Cond::Next,
            // tablegen: DivsStep12Fetch
            Act::DivsStep12Fetch => Cond::Next,
            // tablegen: DivsStep1IdleSelectZeroNonzero
            Act::DivsStep1IdleSelectZeroNonzero => self.divide(entry, true),
            // tablegen: DivsStep2Idle
            Act::DivsStep2Idle => {
                self.set_sr(self.temp as u16);
                Cond::Next
            }
            // tablegen: DivsStep3Fetch
            Act::DivsStep3Fetch => Cond::Next,
            // tablegen: DivsStep3Idle
            Act::DivsStep3Idle => self.divide_trap(),
            // tablegen: DivsStep4Idle
            Act::DivsStep4Idle => Cond::Next,
            // tablegen: DivsStep5FramePcLow
            Act::DivsStep5FramePcLow => self.frame(uop.kind),
            // tablegen: DivsStep6FrameSr
            Act::DivsStep6FrameSr => self.frame(uop.kind),
            // tablegen: DivsStep7FramePcHigh
            Act::DivsStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: DivsStep8VectorHigh
            Act::DivsStep8VectorHigh => self.vector_word(true),
            // tablegen: DivsStep9VectorLow
            Act::DivsStep9VectorLow => self.vector_word(false),
            // tablegen: DivuIterationIdleSelectCountMoreCountDone
            Act::DivuIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: DivuStep10Fetch
            Act::DivuStep10Fetch => Cond::Next,
            // tablegen: DivuStep11Idle
            Act::DivuStep11Idle => Cond::Next,
            // tablegen: DivuStep12Fetch
            Act::DivuStep12Fetch => Cond::Next,
            // tablegen: DivuStep1IdleSelectZeroNonzero
            Act::DivuStep1IdleSelectZeroNonzero => self.divide(entry, false),
            // tablegen: DivuStep2Idle
            Act::DivuStep2Idle => {
                self.set_sr(self.temp as u16);
                Cond::Next
            }
            // tablegen: DivuStep3Fetch
            Act::DivuStep3Fetch => Cond::Next,
            // tablegen: DivuStep3Idle
            Act::DivuStep3Idle => self.divide_trap(),
            // tablegen: DivuStep4Idle
            Act::DivuStep4Idle => Cond::Next,
            // tablegen: DivuStep5FramePcLow
            Act::DivuStep5FramePcLow => self.frame(uop.kind),
            // tablegen: DivuStep6FrameSr
            Act::DivuStep6FrameSr => self.frame(uop.kind),
            // tablegen: DivuStep7FramePcHigh
            Act::DivuStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: DivuStep8VectorHigh
            Act::DivuStep8VectorHigh => self.vector_word(true),
            // tablegen: DivuStep9VectorLow
            Act::DivuStep9VectorLow => self.vector_word(false),
            // tablegen: EntryAddressErrorStep10FrameSsw
            Act::EntryAddressErrorStep10FrameSsw => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep11FrameAddrHigh
            Act::EntryAddressErrorStep11FrameAddrHigh => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep12VectorHigh
            Act::EntryAddressErrorStep12VectorHigh => self.vector_word(true),
            // tablegen: EntryAddressErrorStep13VectorLow
            Act::EntryAddressErrorStep13VectorLow => self.vector_word(false),
            // tablegen: EntryAddressErrorStep14Fetch
            Act::EntryAddressErrorStep14Fetch => Cond::Next,
            // tablegen: EntryAddressErrorStep15Idle
            Act::EntryAddressErrorStep15Idle => Cond::Next,
            // tablegen: EntryAddressErrorStep16Fetch
            Act::EntryAddressErrorStep16Fetch => Cond::Next,
            // tablegen: EntryAddressErrorStep1Idle
            Act::EntryAddressErrorStep1Idle => self.prepare_fixed_exception(
                ExceptionVector::AddressError,
                self.frame_pc,
                true,
                false,
            ),
            // tablegen: EntryAddressErrorStep2Idle
            Act::EntryAddressErrorStep2Idle => Cond::Next,
            // tablegen: EntryAddressErrorStep3Idle
            Act::EntryAddressErrorStep3Idle => Cond::Next,
            // tablegen: EntryAddressErrorStep4Idle
            Act::EntryAddressErrorStep4Idle => Cond::Next,
            // tablegen: EntryAddressErrorStep5FramePcLow
            Act::EntryAddressErrorStep5FramePcLow => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep6FrameSr
            Act::EntryAddressErrorStep6FrameSr => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep7FramePcHigh
            Act::EntryAddressErrorStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep8FrameIr
            Act::EntryAddressErrorStep8FrameIr => self.frame(uop.kind),
            // tablegen: EntryAddressErrorStep9FrameAddrLow
            Act::EntryAddressErrorStep9FrameAddrLow => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep10FrameSsw
            Act::EntryBusErrorStep10FrameSsw => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep11FrameAddrHigh
            Act::EntryBusErrorStep11FrameAddrHigh => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep12VectorHigh
            Act::EntryBusErrorStep12VectorHigh => self.vector_word(true),
            // tablegen: EntryBusErrorStep13VectorLow
            Act::EntryBusErrorStep13VectorLow => self.vector_word(false),
            // tablegen: EntryBusErrorStep14Fetch
            Act::EntryBusErrorStep14Fetch => Cond::Next,
            // tablegen: EntryBusErrorStep15Idle
            Act::EntryBusErrorStep15Idle => Cond::Next,
            // tablegen: EntryBusErrorStep16Fetch
            Act::EntryBusErrorStep16Fetch => Cond::Next,
            // tablegen: EntryBusErrorStep1Idle
            Act::EntryBusErrorStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::BusError, self.frame_pc, true, false)
            }
            // tablegen: EntryBusErrorStep2Idle
            Act::EntryBusErrorStep2Idle => Cond::Next,
            // tablegen: EntryBusErrorStep3Idle
            Act::EntryBusErrorStep3Idle => Cond::Next,
            // tablegen: EntryBusErrorStep4Idle
            Act::EntryBusErrorStep4Idle => Cond::Next,
            // tablegen: EntryBusErrorStep5FramePcLow
            Act::EntryBusErrorStep5FramePcLow => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep6FrameSr
            Act::EntryBusErrorStep6FrameSr => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep7FramePcHigh
            Act::EntryBusErrorStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep8FrameIr
            Act::EntryBusErrorStep8FrameIr => self.frame(uop.kind),
            // tablegen: EntryBusErrorStep9FrameAddrLow
            Act::EntryBusErrorStep9FrameAddrLow => self.frame(uop.kind),
            // tablegen: EntryChkNegativeStep10VectorLow
            Act::EntryChkNegativeStep10VectorLow => self.vector_word(false),
            // tablegen: EntryChkNegativeStep11Fetch
            Act::EntryChkNegativeStep11Fetch => Cond::Next,
            // tablegen: EntryChkNegativeStep12Idle
            Act::EntryChkNegativeStep12Idle => Cond::Next,
            // tablegen: EntryChkNegativeStep13Fetch
            Act::EntryChkNegativeStep13Fetch => Cond::Next,
            // tablegen: EntryChkNegativeStep1Idle
            Act::EntryChkNegativeStep1Idle => Cond::Next,
            // tablegen: EntryChkNegativeStep2Idle
            Act::EntryChkNegativeStep2Idle => Cond::Next,
            // tablegen: EntryChkNegativeStep3Idle
            Act::EntryChkNegativeStep3Idle => Cond::Next,
            // tablegen: EntryChkNegativeStep4Idle
            Act::EntryChkNegativeStep4Idle => self.chk_trap(),
            // tablegen: EntryChkNegativeStep5Idle
            Act::EntryChkNegativeStep5Idle => Cond::Next,
            // tablegen: EntryChkNegativeStep6FramePcLow
            Act::EntryChkNegativeStep6FramePcLow => self.frame(uop.kind),
            // tablegen: EntryChkNegativeStep7FrameSr
            Act::EntryChkNegativeStep7FrameSr => self.frame(uop.kind),
            // tablegen: EntryChkNegativeStep8FramePcHigh
            Act::EntryChkNegativeStep8FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryChkNegativeStep9VectorHigh
            Act::EntryChkNegativeStep9VectorHigh => self.vector_word(true),
            // tablegen: EntryChkUpperStep10Fetch
            Act::EntryChkUpperStep10Fetch => Cond::Next,
            // tablegen: EntryChkUpperStep11Idle
            Act::EntryChkUpperStep11Idle => Cond::Next,
            // tablegen: EntryChkUpperStep12Fetch
            Act::EntryChkUpperStep12Fetch => Cond::Next,
            // tablegen: EntryChkUpperStep1Idle
            Act::EntryChkUpperStep1Idle => Cond::Next,
            // tablegen: EntryChkUpperStep2Idle
            Act::EntryChkUpperStep2Idle => Cond::Next,
            // tablegen: EntryChkUpperStep3Idle
            Act::EntryChkUpperStep3Idle => self.chk_trap(),
            // tablegen: EntryChkUpperStep4Idle
            Act::EntryChkUpperStep4Idle => Cond::Next,
            // tablegen: EntryChkUpperStep5FramePcLow
            Act::EntryChkUpperStep5FramePcLow => self.frame(uop.kind),
            // tablegen: EntryChkUpperStep6FrameSr
            Act::EntryChkUpperStep6FrameSr => self.frame(uop.kind),
            // tablegen: EntryChkUpperStep7FramePcHigh
            Act::EntryChkUpperStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryChkUpperStep8VectorHigh
            Act::EntryChkUpperStep8VectorHigh => self.vector_word(true),
            // tablegen: EntryChkUpperStep9VectorLow
            Act::EntryChkUpperStep9VectorLow => self.vector_word(false),
            // tablegen: EntryDivideZeroStep10Fetch
            Act::EntryDivideZeroStep10Fetch => Cond::Next,
            // tablegen: EntryDivideZeroStep11Idle
            Act::EntryDivideZeroStep11Idle => Cond::Next,
            // tablegen: EntryDivideZeroStep12Fetch
            Act::EntryDivideZeroStep12Fetch => Cond::Next,
            // tablegen: EntryDivideZeroStep1Idle
            Act::EntryDivideZeroStep1Idle => Cond::Next,
            // tablegen: EntryDivideZeroStep2Idle
            Act::EntryDivideZeroStep2Idle => Cond::Next,
            // tablegen: EntryDivideZeroStep3Idle
            Act::EntryDivideZeroStep3Idle => self.divide_trap(),
            // tablegen: EntryDivideZeroStep4Idle
            Act::EntryDivideZeroStep4Idle => Cond::Next,
            // tablegen: EntryDivideZeroStep5FramePcLow
            Act::EntryDivideZeroStep5FramePcLow => self.frame(uop.kind),
            // tablegen: EntryDivideZeroStep6FrameSr
            Act::EntryDivideZeroStep6FrameSr => self.frame(uop.kind),
            // tablegen: EntryDivideZeroStep7FramePcHigh
            Act::EntryDivideZeroStep7FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryDivideZeroStep8VectorHigh
            Act::EntryDivideZeroStep8VectorHigh => self.vector_word(true),
            // tablegen: EntryDivideZeroStep9VectorLow
            Act::EntryDivideZeroStep9VectorLow => self.vector_word(false),
            // tablegen: EntryIllegalStep10Fetch
            Act::EntryIllegalStep10Fetch => Cond::Next,
            // tablegen: EntryIllegalStep1Idle
            Act::EntryIllegalStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::Illegal, self.instr_pc, false, false)
            }
            // tablegen: EntryIllegalStep2Idle
            Act::EntryIllegalStep2Idle => Cond::Next,
            // tablegen: EntryIllegalStep3FramePcLow
            Act::EntryIllegalStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryIllegalStep4FrameSr
            Act::EntryIllegalStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryIllegalStep5FramePcHigh
            Act::EntryIllegalStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryIllegalStep6VectorHigh
            Act::EntryIllegalStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryIllegalStep7VectorLow
            Act::EntryIllegalStep7VectorLow => self.vector_word(false),
            // tablegen: EntryIllegalStep8Fetch
            Act::EntryIllegalStep8Fetch => Cond::Next,
            // tablegen: EntryIllegalStep9Idle
            Act::EntryIllegalStep9Idle => Cond::Next,
            // tablegen: EntryInterruptStep10VectorHigh
            Act::EntryInterruptStep10VectorHigh => self.vector_word(true),
            // tablegen: EntryInterruptStep11VectorLow
            Act::EntryInterruptStep11VectorLow => self.vector_word(false),
            // tablegen: EntryInterruptStep12Fetch
            Act::EntryInterruptStep12Fetch => Cond::Next,
            // tablegen: EntryInterruptStep13Idle
            Act::EntryInterruptStep13Idle => Cond::Next,
            // tablegen: EntryInterruptStep14Fetch
            Act::EntryInterruptStep14Fetch => Cond::Next,
            // tablegen: EntryInterruptStep1Idle
            Act::EntryInterruptStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::Interrupt, self.frame_pc, false, true)
            }
            // tablegen: EntryInterruptStep2Idle
            Act::EntryInterruptStep2Idle => Cond::Next,
            // tablegen: EntryInterruptStep3Idle
            Act::EntryInterruptStep3Idle => Cond::Next,
            // tablegen: EntryInterruptStep4FramePcLow
            Act::EntryInterruptStep4FramePcLow => self.frame(uop.kind),
            // tablegen: EntryInterruptStep5Iack
            Act::EntryInterruptStep5Iack => self.interrupt_acknowledge(),
            // tablegen: EntryInterruptStep6Idle
            Act::EntryInterruptStep6Idle => Cond::Next,
            // tablegen: EntryInterruptStep7Idle
            Act::EntryInterruptStep7Idle => Cond::Next,
            // tablegen: EntryInterruptStep8FrameSr
            Act::EntryInterruptStep8FrameSr => self.frame(uop.kind),
            // tablegen: EntryInterruptStep9FramePcHigh
            Act::EntryInterruptStep9FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryLineAStep10Fetch
            Act::EntryLineAStep10Fetch => Cond::Next,
            // tablegen: EntryLineAStep1Idle
            Act::EntryLineAStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::LineA, self.instr_pc, false, false)
            }
            // tablegen: EntryLineAStep2Idle
            Act::EntryLineAStep2Idle => Cond::Next,
            // tablegen: EntryLineAStep3FramePcLow
            Act::EntryLineAStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryLineAStep4FrameSr
            Act::EntryLineAStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryLineAStep5FramePcHigh
            Act::EntryLineAStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryLineAStep6VectorHigh
            Act::EntryLineAStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryLineAStep7VectorLow
            Act::EntryLineAStep7VectorLow => self.vector_word(false),
            // tablegen: EntryLineAStep8Fetch
            Act::EntryLineAStep8Fetch => Cond::Next,
            // tablegen: EntryLineAStep9Idle
            Act::EntryLineAStep9Idle => Cond::Next,
            // tablegen: EntryLineFStep10Fetch
            Act::EntryLineFStep10Fetch => Cond::Next,
            // tablegen: EntryLineFStep1Idle
            Act::EntryLineFStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::LineF, self.instr_pc, false, false)
            }
            // tablegen: EntryLineFStep2Idle
            Act::EntryLineFStep2Idle => Cond::Next,
            // tablegen: EntryLineFStep3FramePcLow
            Act::EntryLineFStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryLineFStep4FrameSr
            Act::EntryLineFStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryLineFStep5FramePcHigh
            Act::EntryLineFStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryLineFStep6VectorHigh
            Act::EntryLineFStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryLineFStep7VectorLow
            Act::EntryLineFStep7VectorLow => self.vector_word(false),
            // tablegen: EntryLineFStep8Fetch
            Act::EntryLineFStep8Fetch => Cond::Next,
            // tablegen: EntryLineFStep9Idle
            Act::EntryLineFStep9Idle => Cond::Next,
            // tablegen: EntryPrivilegeStep10Fetch
            Act::EntryPrivilegeStep10Fetch => Cond::Next,
            // tablegen: EntryPrivilegeStep1Idle
            Act::EntryPrivilegeStep1Idle => self.prepare_fixed_exception(
                ExceptionVector::Privilege,
                self.instr_pc,
                false,
                false,
            ),
            // tablegen: EntryPrivilegeStep2Idle
            Act::EntryPrivilegeStep2Idle => Cond::Next,
            // tablegen: EntryPrivilegeStep3FramePcLow
            Act::EntryPrivilegeStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryPrivilegeStep4FrameSr
            Act::EntryPrivilegeStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryPrivilegeStep5FramePcHigh
            Act::EntryPrivilegeStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryPrivilegeStep6VectorHigh
            Act::EntryPrivilegeStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryPrivilegeStep7VectorLow
            Act::EntryPrivilegeStep7VectorLow => self.vector_word(false),
            // tablegen: EntryPrivilegeStep8Fetch
            Act::EntryPrivilegeStep8Fetch => Cond::Next,
            // tablegen: EntryPrivilegeStep9Idle
            Act::EntryPrivilegeStep9Idle => Cond::Next,
            // tablegen: EntryResetStep10ResetVector
            Act::EntryResetStep10ResetVector => self.reset_vector(ResetVectorStep::S10),
            // tablegen: EntryResetStep11ResetVector
            Act::EntryResetStep11ResetVector => self.reset_vector(ResetVectorStep::S11),
            // tablegen: EntryResetStep12ResetVector
            Act::EntryResetStep12ResetVector => self.reset_vector(ResetVectorStep::S12),
            // tablegen: EntryResetStep13SupervisorFetch
            Act::EntryResetStep13SupervisorFetch => Cond::Next,
            // tablegen: EntryResetStep14SupervisorFetch
            Act::EntryResetStep14SupervisorFetch => Cond::Next,
            // tablegen: EntryResetStep1Idle
            Act::EntryResetStep1Idle => self.reset_status(),
            // tablegen: EntryResetStep2Idle
            Act::EntryResetStep2Idle => Cond::Next,
            // tablegen: EntryResetStep3Idle
            Act::EntryResetStep3Idle => Cond::Next,
            // tablegen: EntryResetStep4Idle
            Act::EntryResetStep4Idle => Cond::Next,
            // tablegen: EntryResetStep5Idle
            Act::EntryResetStep5Idle => Cond::Next,
            // tablegen: EntryResetStep6Idle
            Act::EntryResetStep6Idle => Cond::Next,
            // tablegen: EntryResetStep7Idle
            Act::EntryResetStep7Idle => Cond::Next,
            // tablegen: EntryResetStep8Idle
            Act::EntryResetStep8Idle => Cond::Next,
            // tablegen: EntryResetStep9ResetVector
            Act::EntryResetStep9ResetVector => self.reset_vector(ResetVectorStep::S9),
            // tablegen: EntryTraceStep10Fetch
            Act::EntryTraceStep10Fetch => Cond::Next,
            // tablegen: EntryTraceStep1Idle
            Act::EntryTraceStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::Trace, self.frame_pc, false, false)
            }
            // tablegen: EntryTraceStep2Idle
            Act::EntryTraceStep2Idle => Cond::Next,
            // tablegen: EntryTraceStep3FramePcLow
            Act::EntryTraceStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryTraceStep4FrameSr
            Act::EntryTraceStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryTraceStep5FramePcHigh
            Act::EntryTraceStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryTraceStep6VectorHigh
            Act::EntryTraceStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryTraceStep7VectorLow
            Act::EntryTraceStep7VectorLow => self.vector_word(false),
            // tablegen: EntryTraceStep8Fetch
            Act::EntryTraceStep8Fetch => Cond::Next,
            // tablegen: EntryTraceStep9Idle
            Act::EntryTraceStep9Idle => Cond::Next,
            // tablegen: EntryTrapStep10Fetch
            Act::EntryTrapStep10Fetch => Cond::Next,
            // tablegen: EntryTrapStep1Idle
            Act::EntryTrapStep1Idle => self.software_trap(),
            // tablegen: EntryTrapStep2Idle
            Act::EntryTrapStep2Idle => Cond::Next,
            // tablegen: EntryTrapStep3FramePcLow
            Act::EntryTrapStep3FramePcLow => self.frame(uop.kind),
            // tablegen: EntryTrapStep4FrameSr
            Act::EntryTrapStep4FrameSr => self.frame(uop.kind),
            // tablegen: EntryTrapStep5FramePcHigh
            Act::EntryTrapStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryTrapStep6VectorHigh
            Act::EntryTrapStep6VectorHigh => self.vector_word(true),
            // tablegen: EntryTrapStep7VectorLow
            Act::EntryTrapStep7VectorLow => self.vector_word(false),
            // tablegen: EntryTrapStep8Fetch
            Act::EntryTrapStep8Fetch => Cond::Next,
            // tablegen: EntryTrapStep9Idle
            Act::EntryTrapStep9Idle => Cond::Next,
            // tablegen: EntryTrapVStep1SupervisorFetch
            Act::EntryTrapVStep1SupervisorFetch => self.overflow_trap(),
            // tablegen: EntryTrapVStep2FramePcLow
            Act::EntryTrapVStep2FramePcLow => self.frame(uop.kind),
            // tablegen: EntryTrapVStep3FrameSr
            Act::EntryTrapVStep3FrameSr => self.frame(uop.kind),
            // tablegen: EntryTrapVStep4FramePcHigh
            Act::EntryTrapVStep4FramePcHigh => self.frame(uop.kind),
            // tablegen: EntryTrapVStep5VectorHigh
            Act::EntryTrapVStep5VectorHigh => self.vector_word(true),
            // tablegen: EntryTrapVStep6VectorLow
            Act::EntryTrapVStep6VectorLow => self.vector_word(false),
            // tablegen: EntryTrapVStep7Fetch
            Act::EntryTrapVStep7Fetch => Cond::Next,
            // tablegen: EntryTrapVStep8Idle
            Act::EntryTrapVStep8Idle => Cond::Next,
            // tablegen: EntryTrapVStep9Fetch
            Act::EntryTrapVStep9Fetch => Cond::Next,
            // tablegen: EorFromDnStep1Fetch
            Act::EorFromDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Xor, ArithmeticDirection::FromDn)
            }
            // tablegen: EorFromDnStep2Idle
            Act::EorFromDnStep2Idle => Cond::Next,
            // tablegen: EorFromDnStep2WriteByte
            Act::EorFromDnStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Xor, ArithmeticDirection::FromDn)
            }
            // tablegen: EorFromDnStep2WriteLow
            Act::EorFromDnStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Xor, ArithmeticDirection::FromDn)
            }
            // tablegen: EorFromDnStep2WriteWord
            Act::EorFromDnStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Xor, ArithmeticDirection::FromDn)
            }
            // tablegen: EorFromDnStep3Idle
            Act::EorFromDnStep3Idle => Cond::Next,
            // tablegen: EorFromDnStep3WriteHigh
            Act::EorFromDnStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Xor, ArithmeticDirection::FromDn)
            }
            // tablegen: EoriCcrStep1Fetch
            Act::EoriCcrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::Xor, false),
            // tablegen: EoriCcrStep2Idle
            Act::EoriCcrStep2Idle => Cond::Next,
            // tablegen: EoriCcrStep3Idle
            Act::EoriCcrStep3Idle => Cond::Next,
            // tablegen: EoriCcrStep4Idle
            Act::EoriCcrStep4Idle => Cond::Next,
            // tablegen: EoriCcrStep5Idle
            Act::EoriCcrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::Xor, false),
            // tablegen: EoriCcrStep6Fetch
            Act::EoriCcrStep6Fetch => Cond::Next,
            // tablegen: EoriCcrStep7Fetch
            Act::EoriCcrStep7Fetch => Cond::Next,
            // tablegen: EoriSrStep1Fetch
            Act::EoriSrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::Xor, true),
            // tablegen: EoriSrStep2Idle
            Act::EoriSrStep2Idle => Cond::Next,
            // tablegen: EoriSrStep3Idle
            Act::EoriSrStep3Idle => Cond::Next,
            // tablegen: EoriSrStep4Idle
            Act::EoriSrStep4Idle => Cond::Next,
            // tablegen: EoriSrStep5Idle
            Act::EoriSrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::Xor, true),
            // tablegen: EoriSrStep6Fetch
            Act::EoriSrStep6Fetch => Cond::Next,
            // tablegen: EoriSrStep7Fetch
            Act::EoriSrStep7Fetch => Cond::Next,
            // tablegen: EoriStep1Fetch
            Act::EoriStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::Xor),
            // tablegen: EoriStep2Fetch
            Act::EoriStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Xor),
            // tablegen: EoriStep2Idle
            Act::EoriStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Xor),
            // tablegen: EoriStep2ReadByte
            Act::EoriStep2ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Xor),
            // tablegen: EoriStep2ReadWord
            Act::EoriStep2ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Xor),
            // tablegen: EoriStep3Fetch
            Act::EoriStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Xor),
            // tablegen: EoriStep3Idle
            Act::EoriStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Xor),
            // tablegen: EoriStep3ReadByte
            Act::EoriStep3ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Xor),
            // tablegen: EoriStep3ReadHigh
            Act::EoriStep3ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Xor),
            // tablegen: EoriStep3ReadWord
            Act::EoriStep3ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Xor),
            // tablegen: EoriStep4Fetch
            Act::EoriStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4Idle
            Act::EoriStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4ReadByte
            Act::EoriStep4ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4ReadHigh
            Act::EoriStep4ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4ReadLow
            Act::EoriStep4ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4ReadWord
            Act::EoriStep4ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4WriteByte
            Act::EoriStep4WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep4WriteWord
            Act::EoriStep4WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Xor),
            // tablegen: EoriStep5Fetch
            Act::EoriStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep5Idle
            Act::EoriStep5Idle => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep5ReadHigh
            Act::EoriStep5ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep5ReadLow
            Act::EoriStep5ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep5WriteByte
            Act::EoriStep5WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep5WriteWord
            Act::EoriStep5WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Xor),
            // tablegen: EoriStep6Fetch
            Act::EoriStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Xor),
            // tablegen: EoriStep6ReadLow
            Act::EoriStep6ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Xor),
            // tablegen: EoriStep6WriteByte
            Act::EoriStep6WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Xor),
            // tablegen: EoriStep6WriteLow
            Act::EoriStep6WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Xor),
            // tablegen: EoriStep6WriteWord
            Act::EoriStep6WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Xor),
            // tablegen: EoriStep7Fetch
            Act::EoriStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Xor),
            // tablegen: EoriStep7WriteHigh
            Act::EoriStep7WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Xor),
            // tablegen: EoriStep7WriteLow
            Act::EoriStep7WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Xor),
            // tablegen: EoriStep8WriteHigh
            Act::EoriStep8WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Xor),
            // tablegen: EoriStep8WriteLow
            Act::EoriStep8WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Xor),
            // tablegen: EoriStep9WriteHigh
            Act::EoriStep9WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S9, Op::Xor),
            // tablegen: Exg17Step1Fetch
            Act::Exg17Step1Fetch => self.exg(false, true),
            // tablegen: Exg17Step2Idle
            Act::Exg17Step2Idle => Cond::Next,
            // tablegen: Exg8Step1Fetch
            Act::Exg8Step1Fetch => self.exg(false, false),
            // tablegen: Exg8Step2Idle
            Act::Exg8Step2Idle => Cond::Next,
            // tablegen: Exg9Step1Fetch
            Act::Exg9Step1Fetch => self.exg(true, true),
            // tablegen: Exg9Step2Idle
            Act::Exg9Step2Idle => Cond::Next,
            // tablegen: ExtLStep1Fetch
            Act::ExtLStep1Fetch => self.extend(Size::Long, false),
            // tablegen: ExtWStep1Fetch
            Act::ExtWStep1Fetch => self.extend(Size::Word, false),
            // tablegen: FromSrStep1Fetch
            Act::FromSrStep1Fetch => self.move_from_sr(entry, uop.kind),
            // tablegen: FromSrStep2Idle
            Act::FromSrStep2Idle => self.move_from_sr(entry, uop.kind),
            // tablegen: FromSrStep2WriteWord
            Act::FromSrStep2WriteWord => self.move_from_sr(entry, uop.kind),
            // tablegen: IllegalStep10Fetch
            Act::IllegalStep10Fetch => Cond::Next,
            // tablegen: IllegalStep1Idle
            Act::IllegalStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::Illegal, self.instr_pc, false, false)
            }
            // tablegen: IllegalStep2Idle
            Act::IllegalStep2Idle => Cond::Next,
            // tablegen: IllegalStep3FramePcLow
            Act::IllegalStep3FramePcLow => self.frame(uop.kind),
            // tablegen: IllegalStep4FrameSr
            Act::IllegalStep4FrameSr => self.frame(uop.kind),
            // tablegen: IllegalStep5FramePcHigh
            Act::IllegalStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: IllegalStep6VectorHigh
            Act::IllegalStep6VectorHigh => self.vector_word(true),
            // tablegen: IllegalStep7VectorLow
            Act::IllegalStep7VectorLow => self.vector_word(false),
            // tablegen: IllegalStep8Fetch
            Act::IllegalStep8Fetch => Cond::Next,
            // tablegen: IllegalStep9Idle
            Act::IllegalStep9Idle => Cond::Next,
            // tablegen: JmpStep1Fetch
            Act::JmpStep1Fetch => self.control_ea(entry, uop, ControlEaStep::S1, true, false),
            // tablegen: JmpStep1Idle
            Act::JmpStep1Idle => self.control_ea(entry, uop, ControlEaStep::S1, true, false),
            // tablegen: JmpStep2Fetch
            Act::JmpStep2Fetch => self.control_ea(entry, uop, ControlEaStep::S2, true, false),
            // tablegen: JmpStep2Idle
            Act::JmpStep2Idle => self.control_ea(entry, uop, ControlEaStep::S2, true, false),
            // tablegen: JmpStep3Fetch
            Act::JmpStep3Fetch => self.control_ea(entry, uop, ControlEaStep::S3, true, false),
            // tablegen: JmpStep3Idle
            Act::JmpStep3Idle => self.control_ea(entry, uop, ControlEaStep::S3, true, false),
            // tablegen: JmpStep4Fetch
            Act::JmpStep4Fetch => self.control_ea(entry, uop, ControlEaStep::S4, true, false),
            // tablegen: JmpStep5Fetch
            Act::JmpStep5Fetch => self.control_ea(entry, uop, ControlEaStep::S5, true, false),
            // tablegen: JsrStep1Fetch
            Act::JsrStep1Fetch => self.control_ea(entry, uop, ControlEaStep::S1, true, false),
            // tablegen: JsrStep1Idle
            Act::JsrStep1Idle => self.control_ea(entry, uop, ControlEaStep::S1, true, false),
            // tablegen: JsrStep2Fetch
            Act::JsrStep2Fetch => self.control_ea(entry, uop, ControlEaStep::S2, true, false),
            // tablegen: JsrStep2Idle
            Act::JsrStep2Idle => self.control_ea(entry, uop, ControlEaStep::S2, true, false),
            // tablegen: JsrStep2WriteHigh
            Act::JsrStep2WriteHigh => self.control_ea(entry, uop, ControlEaStep::S2, true, false),
            // tablegen: JsrStep3Idle
            Act::JsrStep3Idle => self.control_ea(entry, uop, ControlEaStep::S3, true, false),
            // tablegen: JsrStep3WriteHigh
            Act::JsrStep3WriteHigh => self.control_ea(entry, uop, ControlEaStep::S3, true, false),
            // tablegen: JsrStep3WriteLow
            Act::JsrStep3WriteLow => self.control_ea(entry, uop, ControlEaStep::S3, true, false),
            // tablegen: JsrStep4Fetch
            Act::JsrStep4Fetch => self.control_ea(entry, uop, ControlEaStep::S4, true, false),
            // tablegen: JsrStep4WriteLow
            Act::JsrStep4WriteLow => self.control_ea(entry, uop, ControlEaStep::S4, true, false),
            // tablegen: JsrStep5Fetch
            Act::JsrStep5Fetch => self.control_ea(entry, uop, ControlEaStep::S5, true, false),
            // tablegen: JsrStep5WriteHigh
            Act::JsrStep5WriteHigh => self.control_ea(entry, uop, ControlEaStep::S5, true, false),
            // tablegen: JsrStep6WriteLow
            Act::JsrStep6WriteLow => self.control_ea(entry, uop, ControlEaStep::S6, true, false),
            // tablegen: JsrStep7Fetch
            Act::JsrStep7Fetch => self.control_ea(entry, uop, ControlEaStep::S7, true, false),
            // tablegen: LeaStep1Fetch
            Act::LeaStep1Fetch => self.control_ea(entry, uop, ControlEaStep::S1, false, false),
            // tablegen: LeaStep1Idle
            Act::LeaStep1Idle => self.control_ea(entry, uop, ControlEaStep::S1, false, false),
            // tablegen: LeaStep2Fetch
            Act::LeaStep2Fetch => self.control_ea(entry, uop, ControlEaStep::S2, false, false),
            // tablegen: LeaStep3Fetch
            Act::LeaStep3Fetch => self.control_ea(entry, uop, ControlEaStep::S3, false, false),
            // tablegen: LeaStep3Idle
            Act::LeaStep3Idle => self.control_ea(entry, uop, ControlEaStep::S3, false, false),
            // tablegen: LeaStep4Fetch
            Act::LeaStep4Fetch => self.control_ea(entry, uop, ControlEaStep::S4, false, false),
            // tablegen: LineaStep10Fetch
            Act::LineaStep10Fetch => Cond::Next,
            // tablegen: LineaStep1Idle
            Act::LineaStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::LineA, self.instr_pc, false, false)
            }
            // tablegen: LineaStep2Idle
            Act::LineaStep2Idle => Cond::Next,
            // tablegen: LineaStep3FramePcLow
            Act::LineaStep3FramePcLow => self.frame(uop.kind),
            // tablegen: LineaStep4FrameSr
            Act::LineaStep4FrameSr => self.frame(uop.kind),
            // tablegen: LineaStep5FramePcHigh
            Act::LineaStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: LineaStep6VectorHigh
            Act::LineaStep6VectorHigh => self.vector_word(true),
            // tablegen: LineaStep7VectorLow
            Act::LineaStep7VectorLow => self.vector_word(false),
            // tablegen: LineaStep8Fetch
            Act::LineaStep8Fetch => Cond::Next,
            // tablegen: LineaStep9Idle
            Act::LineaStep9Idle => Cond::Next,
            // tablegen: LinefStep10Fetch
            Act::LinefStep10Fetch => Cond::Next,
            // tablegen: LinefStep1Idle
            Act::LinefStep1Idle => {
                self.prepare_fixed_exception(ExceptionVector::LineF, self.instr_pc, false, false)
            }
            // tablegen: LinefStep2Idle
            Act::LinefStep2Idle => Cond::Next,
            // tablegen: LinefStep3FramePcLow
            Act::LinefStep3FramePcLow => self.frame(uop.kind),
            // tablegen: LinefStep4FrameSr
            Act::LinefStep4FrameSr => self.frame(uop.kind),
            // tablegen: LinefStep5FramePcHigh
            Act::LinefStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: LinefStep6VectorHigh
            Act::LinefStep6VectorHigh => self.vector_word(true),
            // tablegen: LinefStep7VectorLow
            Act::LinefStep7VectorLow => self.vector_word(false),
            // tablegen: LinefStep8Fetch
            Act::LinefStep8Fetch => Cond::Next,
            // tablegen: LinefStep9Idle
            Act::LinefStep9Idle => Cond::Next,
            // tablegen: LinkStep1Fetch
            Act::LinkStep1Fetch => self.link(uop.kind, LinkStep::S1),
            // tablegen: LinkStep2WriteHigh
            Act::LinkStep2WriteHigh => self.link(uop.kind, LinkStep::S2),
            // tablegen: LinkStep3WriteLow
            Act::LinkStep3WriteLow => self.link(uop.kind, LinkStep::S3),
            // tablegen: LinkStep4Fetch
            Act::LinkStep4Fetch => self.link(uop.kind, LinkStep::S4),
            // tablegen: LslImmIterationIdleSelectCountMoreCountDone
            Act::LslImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: LslImmStep1Fetch
            Act::LslImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: LslImmStep2Idle
            Act::LslImmStep2Idle => Cond::Next,
            // tablegen: LslImmStep3Idle
            Act::LslImmStep3Idle => Cond::Next,
            // tablegen: LslMemStep1Fetch
            Act::LslMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: LslMemStep2WriteWord
            Act::LslMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: LslRegIterationIdleSelectCountMoreCountDone
            Act::LslRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: LslRegStep1Fetch
            Act::LslRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: LslRegStep2Idle
            Act::LslRegStep2Idle => Cond::Next,
            // tablegen: LslRegStep2IdleSelectCountEnterCountSkip
            Act::LslRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: LslRegStep3IdleSelectCountEnterCountSkip
            Act::LslRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: LsrImmIterationIdleSelectCountMoreCountDone
            Act::LsrImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: LsrImmStep1Fetch
            Act::LsrImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: LsrImmStep2Idle
            Act::LsrImmStep2Idle => Cond::Next,
            // tablegen: LsrImmStep3Idle
            Act::LsrImmStep3Idle => Cond::Next,
            // tablegen: LsrMemStep1Fetch
            Act::LsrMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: LsrMemStep2WriteWord
            Act::LsrMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: LsrRegIterationIdleSelectCountMoreCountDone
            Act::LsrRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: LsrRegStep1Fetch
            Act::LsrRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: LsrRegStep2Idle
            Act::LsrRegStep2Idle => Cond::Next,
            // tablegen: LsrRegStep2IdleSelectCountEnterCountSkip
            Act::LsrRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: LsrRegStep3IdleSelectCountEnterCountSkip
            Act::LsrRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: MoveStep1Fetch
            Act::MoveStep1Fetch => self.move_data(entry, uop.kind, MoveStep::S1),
            // tablegen: MoveStep1WriteByte
            Act::MoveStep1WriteByte => self.move_data(entry, uop.kind, MoveStep::S1),
            // tablegen: MoveStep1WriteHigh
            Act::MoveStep1WriteHigh => self.move_data(entry, uop.kind, MoveStep::S1),
            // tablegen: MoveStep1WriteWord
            Act::MoveStep1WriteWord => self.move_data(entry, uop.kind, MoveStep::S1),
            // tablegen: MoveStep2Fetch
            Act::MoveStep2Fetch => self.move_data(entry, uop.kind, MoveStep::S2),
            // tablegen: MoveStep2WriteByte
            Act::MoveStep2WriteByte => self.move_data(entry, uop.kind, MoveStep::S2),
            // tablegen: MoveStep2WriteLow
            Act::MoveStep2WriteLow => self.move_data(entry, uop.kind, MoveStep::S2),
            // tablegen: MoveStep2WriteWord
            Act::MoveStep2WriteWord => self.move_data(entry, uop.kind, MoveStep::S2),
            // tablegen: MoveStep3Fetch
            Act::MoveStep3Fetch => self.move_data(entry, uop.kind, MoveStep::S3),
            // tablegen: MoveStep3WriteHigh
            Act::MoveStep3WriteHigh => self.move_data(entry, uop.kind, MoveStep::S3),
            // tablegen: MoveStep4Fetch
            Act::MoveStep4Fetch => self.move_data(entry, uop.kind, MoveStep::S4),
            // tablegen: MoveUspStep1Fetch
            Act::MoveUspStep1Fetch => self.move_usp(),
            // tablegen: MoveaStep1Fetch
            Act::MoveaStep1Fetch => self.move_data(entry, uop.kind, MoveStep::S1),
            // tablegen: MovemLoadIteration1ProgramHigh
            Act::MovemLoadIteration1ProgramHigh => {
                self.movem(entry, uop, MovemStep::S0, true, false, false)
            }
            // tablegen: MovemLoadIteration1ReadHigh
            Act::MovemLoadIteration1ReadHigh => {
                self.movem(entry, uop, MovemStep::S0, true, false, false)
            }
            // tablegen: MovemLoadIteration2ProgramLowSelectCountMoreCountDone
            Act::MovemLoadIteration2ProgramLowSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, true, false, true)
            }
            // tablegen: MovemLoadIteration2ReadLowSelectCountMoreCountDone
            Act::MovemLoadIteration2ReadLowSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, true, false, true)
            }
            // tablegen: MovemLoadIterationProgramWordSelectCountMoreCountDone
            Act::MovemLoadIterationProgramWordSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, true, false, true)
            }
            // tablegen: MovemLoadIterationReadWordSelectCountMoreCountDone
            Act::MovemLoadIterationReadWordSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, true, false, true)
            }
            // tablegen: MovemLoadStep1Fetch
            Act::MovemLoadStep1Fetch => self.movem(entry, uop, MovemStep::S1, true, false, false),
            // tablegen: MovemLoadStep1FetchSelectCountEnterCountSkip
            Act::MovemLoadStep1FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S1, true, true, false)
            }
            // tablegen: MovemLoadStep2Fetch
            Act::MovemLoadStep2Fetch => self.movem(entry, uop, MovemStep::S2, true, false, false),
            // tablegen: MovemLoadStep2FetchSelectCountEnterCountSkip
            Act::MovemLoadStep2FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S2, true, true, false)
            }
            // tablegen: MovemLoadStep2Idle
            Act::MovemLoadStep2Idle => self.movem(entry, uop, MovemStep::S2, true, false, false),
            // tablegen: MovemLoadStep3FetchSelectCountEnterCountSkip
            Act::MovemLoadStep3FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S3, true, true, false)
            }
            // tablegen: MovemLoadStep3ReadWord
            Act::MovemLoadStep3ReadWord => {
                self.movem(entry, uop, MovemStep::S3, true, false, false)
            }
            // tablegen: MovemLoadStep4Fetch
            Act::MovemLoadStep4Fetch => self.movem(entry, uop, MovemStep::S4, true, false, false),
            // tablegen: MovemLoadStep4ProgramWord
            Act::MovemLoadStep4ProgramWord => {
                self.movem(entry, uop, MovemStep::S4, true, false, false)
            }
            // tablegen: MovemLoadStep4ReadWord
            Act::MovemLoadStep4ReadWord => {
                self.movem(entry, uop, MovemStep::S4, true, false, false)
            }
            // tablegen: MovemLoadStep5Fetch
            Act::MovemLoadStep5Fetch => self.movem(entry, uop, MovemStep::S5, true, false, false),
            // tablegen: MovemLoadStep5ProgramWord
            Act::MovemLoadStep5ProgramWord => {
                self.movem(entry, uop, MovemStep::S5, true, false, false)
            }
            // tablegen: MovemLoadStep5ReadWord
            Act::MovemLoadStep5ReadWord => {
                self.movem(entry, uop, MovemStep::S5, true, false, false)
            }
            // tablegen: MovemLoadStep6Fetch
            Act::MovemLoadStep6Fetch => self.movem(entry, uop, MovemStep::S6, true, false, false),
            // tablegen: MovemStoreIteration1WriteHigh
            Act::MovemStoreIteration1WriteHigh => {
                self.movem(entry, uop, MovemStep::S0, false, false, false)
            }
            // tablegen: MovemStoreIteration1WriteLow
            Act::MovemStoreIteration1WriteLow => {
                self.movem(entry, uop, MovemStep::S0, false, false, false)
            }
            // tablegen: MovemStoreIteration2WriteHighSelectCountMoreCountDone
            Act::MovemStoreIteration2WriteHighSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, false, false, true)
            }
            // tablegen: MovemStoreIteration2WriteLowSelectCountMoreCountDone
            Act::MovemStoreIteration2WriteLowSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, false, false, true)
            }
            // tablegen: MovemStoreIterationWriteWordSelectCountMoreCountDone
            Act::MovemStoreIterationWriteWordSelectCountMoreCountDone => {
                self.movem(entry, uop, MovemStep::S0, false, false, true)
            }
            // tablegen: MovemStoreStep1Fetch
            Act::MovemStoreStep1Fetch => self.movem(entry, uop, MovemStep::S1, false, false, false),
            // tablegen: MovemStoreStep1FetchSelectCountEnterCountSkip
            Act::MovemStoreStep1FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S1, false, true, false)
            }
            // tablegen: MovemStoreStep2Fetch
            Act::MovemStoreStep2Fetch => self.movem(entry, uop, MovemStep::S2, false, false, false),
            // tablegen: MovemStoreStep2FetchSelectCountEnterCountSkip
            Act::MovemStoreStep2FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S2, false, true, false)
            }
            // tablegen: MovemStoreStep2Idle
            Act::MovemStoreStep2Idle => self.movem(entry, uop, MovemStep::S2, false, false, false),
            // tablegen: MovemStoreStep3Fetch
            Act::MovemStoreStep3Fetch => self.movem(entry, uop, MovemStep::S3, false, false, false),
            // tablegen: MovemStoreStep3FetchSelectCountEnterCountSkip
            Act::MovemStoreStep3FetchSelectCountEnterCountSkip => {
                self.movem(entry, uop, MovemStep::S3, false, true, false)
            }
            // tablegen: MovemStoreStep4Fetch
            Act::MovemStoreStep4Fetch => self.movem(entry, uop, MovemStep::S4, false, false, false),
            // tablegen: MovemStoreStep5Fetch
            Act::MovemStoreStep5Fetch => self.movem(entry, uop, MovemStep::S5, false, false, false),
            // tablegen: MovepLoadStep1Fetch
            Act::MovepLoadStep1Fetch => self.movep(entry.size, uop.kind, MovepStep::S1, true),
            // tablegen: MovepLoadStep2ReadByte
            Act::MovepLoadStep2ReadByte => self.movep(entry.size, uop.kind, MovepStep::S2, true),
            // tablegen: MovepLoadStep3ReadByte
            Act::MovepLoadStep3ReadByte => self.movep(entry.size, uop.kind, MovepStep::S3, true),
            // tablegen: MovepLoadStep4Fetch
            Act::MovepLoadStep4Fetch => self.movep(entry.size, uop.kind, MovepStep::S4, true),
            // tablegen: MovepLoadStep4ReadByte
            Act::MovepLoadStep4ReadByte => self.movep(entry.size, uop.kind, MovepStep::S4, true),
            // tablegen: MovepLoadStep5ReadByte
            Act::MovepLoadStep5ReadByte => self.movep(entry.size, uop.kind, MovepStep::S5, true),
            // tablegen: MovepLoadStep6Fetch
            Act::MovepLoadStep6Fetch => self.movep(entry.size, uop.kind, MovepStep::S6, true),
            // tablegen: MovepStoreStep1Fetch
            Act::MovepStoreStep1Fetch => self.movep(entry.size, uop.kind, MovepStep::S1, false),
            // tablegen: MovepStoreStep2WriteByte
            Act::MovepStoreStep2WriteByte => self.movep(entry.size, uop.kind, MovepStep::S2, false),
            // tablegen: MovepStoreStep3WriteByte
            Act::MovepStoreStep3WriteByte => self.movep(entry.size, uop.kind, MovepStep::S3, false),
            // tablegen: MovepStoreStep4Fetch
            Act::MovepStoreStep4Fetch => self.movep(entry.size, uop.kind, MovepStep::S4, false),
            // tablegen: MovepStoreStep4WriteByte
            Act::MovepStoreStep4WriteByte => self.movep(entry.size, uop.kind, MovepStep::S4, false),
            // tablegen: MovepStoreStep5WriteByte
            Act::MovepStoreStep5WriteByte => self.movep(entry.size, uop.kind, MovepStep::S5, false),
            // tablegen: MovepStoreStep6Fetch
            Act::MovepStoreStep6Fetch => self.movep(entry.size, uop.kind, MovepStep::S6, false),
            // tablegen: MoveqStep1Fetch
            Act::MoveqStep1Fetch => self.moveq(),
            // tablegen: MulsIterationIdleSelectCountMoreCountDone
            Act::MulsIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: MulsStep10Idle
            Act::MulsStep10Idle => Cond::Next,
            // tablegen: MulsStep11Idle
            Act::MulsStep11Idle => Cond::Next,
            // tablegen: MulsStep12Idle
            Act::MulsStep12Idle => Cond::Next,
            // tablegen: MulsStep13Idle
            Act::MulsStep13Idle => Cond::Next,
            // tablegen: MulsStep14Idle
            Act::MulsStep14Idle => Cond::Next,
            // tablegen: MulsStep15Idle
            Act::MulsStep15Idle => Cond::Next,
            // tablegen: MulsStep16Idle
            Act::MulsStep16Idle => Cond::Next,
            // tablegen: MulsStep17Idle
            Act::MulsStep17Idle => Cond::Next,
            // tablegen: MulsStep18IdleSelectCountEnterCountSkip
            Act::MulsStep18IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: MulsStep1Fetch
            Act::MulsStep1Fetch => self.multiply(entry, true),
            // tablegen: MulsStep2Idle
            Act::MulsStep2Idle => Cond::Next,
            // tablegen: MulsStep3Idle
            Act::MulsStep3Idle => Cond::Next,
            // tablegen: MulsStep4Idle
            Act::MulsStep4Idle => Cond::Next,
            // tablegen: MulsStep5Idle
            Act::MulsStep5Idle => Cond::Next,
            // tablegen: MulsStep6Idle
            Act::MulsStep6Idle => Cond::Next,
            // tablegen: MulsStep7Idle
            Act::MulsStep7Idle => Cond::Next,
            // tablegen: MulsStep8Idle
            Act::MulsStep8Idle => Cond::Next,
            // tablegen: MulsStep9Idle
            Act::MulsStep9Idle => Cond::Next,
            // tablegen: MuluIterationIdleSelectCountMoreCountDone
            Act::MuluIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: MuluStep10Idle
            Act::MuluStep10Idle => Cond::Next,
            // tablegen: MuluStep11Idle
            Act::MuluStep11Idle => Cond::Next,
            // tablegen: MuluStep12Idle
            Act::MuluStep12Idle => Cond::Next,
            // tablegen: MuluStep13Idle
            Act::MuluStep13Idle => Cond::Next,
            // tablegen: MuluStep14Idle
            Act::MuluStep14Idle => Cond::Next,
            // tablegen: MuluStep15Idle
            Act::MuluStep15Idle => Cond::Next,
            // tablegen: MuluStep16Idle
            Act::MuluStep16Idle => Cond::Next,
            // tablegen: MuluStep17Idle
            Act::MuluStep17Idle => Cond::Next,
            // tablegen: MuluStep18IdleSelectCountEnterCountSkip
            Act::MuluStep18IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: MuluStep1Fetch
            Act::MuluStep1Fetch => self.multiply(entry, false),
            // tablegen: MuluStep2Idle
            Act::MuluStep2Idle => Cond::Next,
            // tablegen: MuluStep3Idle
            Act::MuluStep3Idle => Cond::Next,
            // tablegen: MuluStep4Idle
            Act::MuluStep4Idle => Cond::Next,
            // tablegen: MuluStep5Idle
            Act::MuluStep5Idle => Cond::Next,
            // tablegen: MuluStep6Idle
            Act::MuluStep6Idle => Cond::Next,
            // tablegen: MuluStep7Idle
            Act::MuluStep7Idle => Cond::Next,
            // tablegen: MuluStep8Idle
            Act::MuluStep8Idle => Cond::Next,
            // tablegen: MuluStep9Idle
            Act::MuluStep9Idle => Cond::Next,
            // tablegen: NbcdStep1Fetch
            Act::NbcdStep1Fetch => self.nbcd(entry, uop.kind),
            // tablegen: NbcdStep2Idle
            Act::NbcdStep2Idle => self.nbcd(entry, uop.kind),
            // tablegen: NbcdStep2WriteByte
            Act::NbcdStep2WriteByte => self.nbcd(entry, uop.kind),
            // tablegen: NegStep1Fetch
            Act::NegStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Neg, ArithmeticDirection::Unary)
            }
            // tablegen: NegStep2Idle
            Act::NegStep2Idle => Cond::Next,
            // tablegen: NegStep2WriteByte
            Act::NegStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Neg, ArithmeticDirection::Unary)
            }
            // tablegen: NegStep2WriteLow
            Act::NegStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Neg, ArithmeticDirection::Unary)
            }
            // tablegen: NegStep2WriteWord
            Act::NegStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Neg, ArithmeticDirection::Unary)
            }
            // tablegen: NegStep3WriteHigh
            Act::NegStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Neg, ArithmeticDirection::Unary)
            }
            // tablegen: NegxStep1Fetch
            Act::NegxStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Negx, ArithmeticDirection::Unary)
            }
            // tablegen: NegxStep2Idle
            Act::NegxStep2Idle => Cond::Next,
            // tablegen: NegxStep2WriteByte
            Act::NegxStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Negx, ArithmeticDirection::Unary)
            }
            // tablegen: NegxStep2WriteLow
            Act::NegxStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Negx, ArithmeticDirection::Unary)
            }
            // tablegen: NegxStep2WriteWord
            Act::NegxStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Negx, ArithmeticDirection::Unary)
            }
            // tablegen: NegxStep3WriteHigh
            Act::NegxStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Negx, ArithmeticDirection::Unary)
            }
            // tablegen: NopStep1Fetch
            Act::NopStep1Fetch => Cond::Next,
            // tablegen: NotStep1Fetch
            Act::NotStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Not, ArithmeticDirection::Unary)
            }
            // tablegen: NotStep2Idle
            Act::NotStep2Idle => Cond::Next,
            // tablegen: NotStep2WriteByte
            Act::NotStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Not, ArithmeticDirection::Unary)
            }
            // tablegen: NotStep2WriteLow
            Act::NotStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Not, ArithmeticDirection::Unary)
            }
            // tablegen: NotStep2WriteWord
            Act::NotStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Not, ArithmeticDirection::Unary)
            }
            // tablegen: NotStep3WriteHigh
            Act::NotStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Not, ArithmeticDirection::Unary)
            }
            // tablegen: OrFromDnStep1Fetch
            Act::OrFromDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::FromDn)
            }
            // tablegen: OrFromDnStep2WriteByte
            Act::OrFromDnStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::FromDn)
            }
            // tablegen: OrFromDnStep2WriteLow
            Act::OrFromDnStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::FromDn)
            }
            // tablegen: OrFromDnStep2WriteWord
            Act::OrFromDnStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::FromDn)
            }
            // tablegen: OrFromDnStep3WriteHigh
            Act::OrFromDnStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::FromDn)
            }
            // tablegen: OrToDnStep1Fetch
            Act::OrToDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Or, ArithmeticDirection::ToDn)
            }
            // tablegen: OrToDnStep2Idle
            Act::OrToDnStep2Idle => Cond::Next,
            // tablegen: OrToDnStep3Idle
            Act::OrToDnStep3Idle => Cond::Next,
            // tablegen: OriCcrStep1Fetch
            Act::OriCcrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::Or, false),
            // tablegen: OriCcrStep2Idle
            Act::OriCcrStep2Idle => Cond::Next,
            // tablegen: OriCcrStep3Idle
            Act::OriCcrStep3Idle => Cond::Next,
            // tablegen: OriCcrStep4Idle
            Act::OriCcrStep4Idle => Cond::Next,
            // tablegen: OriCcrStep5Idle
            Act::OriCcrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::Or, false),
            // tablegen: OriCcrStep6Fetch
            Act::OriCcrStep6Fetch => Cond::Next,
            // tablegen: OriCcrStep7Fetch
            Act::OriCcrStep7Fetch => Cond::Next,
            // tablegen: OriSrStep1Fetch
            Act::OriSrStep1Fetch => self.status_imm(StatusImmediateStep::S1, Op::Or, true),
            // tablegen: OriSrStep2Idle
            Act::OriSrStep2Idle => Cond::Next,
            // tablegen: OriSrStep3Idle
            Act::OriSrStep3Idle => Cond::Next,
            // tablegen: OriSrStep4Idle
            Act::OriSrStep4Idle => Cond::Next,
            // tablegen: OriSrStep5Idle
            Act::OriSrStep5Idle => self.status_imm(StatusImmediateStep::S5, Op::Or, true),
            // tablegen: OriSrStep6Fetch
            Act::OriSrStep6Fetch => Cond::Next,
            // tablegen: OriSrStep7Fetch
            Act::OriSrStep7Fetch => Cond::Next,
            // tablegen: OriStep1Fetch
            Act::OriStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::Or),
            // tablegen: OriStep2Fetch
            Act::OriStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Or),
            // tablegen: OriStep2Idle
            Act::OriStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Or),
            // tablegen: OriStep2ReadByte
            Act::OriStep2ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Or),
            // tablegen: OriStep2ReadWord
            Act::OriStep2ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Or),
            // tablegen: OriStep3Fetch
            Act::OriStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Or),
            // tablegen: OriStep3Idle
            Act::OriStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Or),
            // tablegen: OriStep3ReadByte
            Act::OriStep3ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Or),
            // tablegen: OriStep3ReadHigh
            Act::OriStep3ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Or),
            // tablegen: OriStep3ReadWord
            Act::OriStep3ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Or),
            // tablegen: OriStep4Fetch
            Act::OriStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4Idle
            Act::OriStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4ReadByte
            Act::OriStep4ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4ReadHigh
            Act::OriStep4ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4ReadLow
            Act::OriStep4ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4ReadWord
            Act::OriStep4ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4WriteByte
            Act::OriStep4WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep4WriteWord
            Act::OriStep4WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Or),
            // tablegen: OriStep5Fetch
            Act::OriStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep5Idle
            Act::OriStep5Idle => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep5ReadHigh
            Act::OriStep5ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep5ReadLow
            Act::OriStep5ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep5WriteByte
            Act::OriStep5WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep5WriteWord
            Act::OriStep5WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Or),
            // tablegen: OriStep6Fetch
            Act::OriStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Or),
            // tablegen: OriStep6ReadLow
            Act::OriStep6ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Or),
            // tablegen: OriStep6WriteByte
            Act::OriStep6WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Or),
            // tablegen: OriStep6WriteLow
            Act::OriStep6WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Or),
            // tablegen: OriStep6WriteWord
            Act::OriStep6WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Or),
            // tablegen: OriStep7Fetch
            Act::OriStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Or),
            // tablegen: OriStep7WriteHigh
            Act::OriStep7WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Or),
            // tablegen: OriStep7WriteLow
            Act::OriStep7WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Or),
            // tablegen: OriStep8WriteHigh
            Act::OriStep8WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Or),
            // tablegen: OriStep8WriteLow
            Act::OriStep8WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Or),
            // tablegen: OriStep9WriteHigh
            Act::OriStep9WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S9, Op::Or),
            // tablegen: PeaStep1Fetch
            Act::PeaStep1Fetch => self.control_ea(entry, uop, ControlEaStep::S1, false, true),
            // tablegen: PeaStep1Idle
            Act::PeaStep1Idle => self.control_ea(entry, uop, ControlEaStep::S1, false, true),
            // tablegen: PeaStep2Fetch
            Act::PeaStep2Fetch => self.control_ea(entry, uop, ControlEaStep::S2, false, true),
            // tablegen: PeaStep2WriteHigh
            Act::PeaStep2WriteHigh => self.control_ea(entry, uop, ControlEaStep::S2, false, true),
            // tablegen: PeaStep3Idle
            Act::PeaStep3Idle => self.control_ea(entry, uop, ControlEaStep::S3, false, true),
            // tablegen: PeaStep3WriteHigh
            Act::PeaStep3WriteHigh => self.control_ea(entry, uop, ControlEaStep::S3, false, true),
            // tablegen: PeaStep3WriteLow
            Act::PeaStep3WriteLow => self.control_ea(entry, uop, ControlEaStep::S3, false, true),
            // tablegen: PeaStep4Fetch
            Act::PeaStep4Fetch => self.control_ea(entry, uop, ControlEaStep::S4, false, true),
            // tablegen: PeaStep4WriteLow
            Act::PeaStep4WriteLow => self.control_ea(entry, uop, ControlEaStep::S4, false, true),
            // tablegen: PeaStep5Fetch
            Act::PeaStep5Fetch => self.control_ea(entry, uop, ControlEaStep::S5, false, true),
            // tablegen: PeaStep5WriteHigh
            Act::PeaStep5WriteHigh => self.control_ea(entry, uop, ControlEaStep::S5, false, true),
            // tablegen: PeaStep6WriteLow
            Act::PeaStep6WriteLow => self.control_ea(entry, uop, ControlEaStep::S6, false, true),
            // tablegen: ReadAbsLBExtension1Fetch
            Act::ReadAbsLBExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLBExtension2Fetch
            Act::ReadAbsLBExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S2, false),
            // tablegen: ReadAbsLBRead3ReadByte
            Act::ReadAbsLBRead3ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLLExtension1Fetch
            Act::ReadAbsLLExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLLExtension2Fetch
            Act::ReadAbsLLExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S2, false),
            // tablegen: ReadAbsLLRead3ReadHigh
            Act::ReadAbsLLRead3ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLLRead4ReadLow
            Act::ReadAbsLLRead4ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLWExtension1Fetch
            Act::ReadAbsLWExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsLWExtension2Fetch
            Act::ReadAbsLWExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S2, false),
            // tablegen: ReadAbsLWRead3ReadWord
            Act::ReadAbsLWRead3ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWBExtension1Fetch
            Act::ReadAbsWBExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWBRead2ReadByte
            Act::ReadAbsWBRead2ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWLExtension1Fetch
            Act::ReadAbsWLExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWLRead2ReadHigh
            Act::ReadAbsWLRead2ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWLRead3ReadLow
            Act::ReadAbsWLRead3ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWWExtension1Fetch
            Act::ReadAbsWWExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadAbsWWRead2ReadWord
            Act::ReadAbsWWRead2ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispBExtension1Fetch
            Act::ReadDispBExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispBRead2ReadByte
            Act::ReadDispBRead2ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispLExtension1Fetch
            Act::ReadDispLExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispLRead2ReadHigh
            Act::ReadDispLRead2ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispLRead3ReadLow
            Act::ReadDispLRead3ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispWExtension1Fetch
            Act::ReadDispWExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadDispWRead2ReadWord
            Act::ReadDispWRead2ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxBExtension2Fetch
            Act::ReadIdxBExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxBIndexIdle1Idle
            Act::ReadIdxBIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxBRead3ReadByte
            Act::ReadIdxBRead3ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxLExtension2Fetch
            Act::ReadIdxLExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxLIndexIdle1Idle
            Act::ReadIdxLIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxLRead3ReadHigh
            Act::ReadIdxLRead3ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxLRead4ReadLow
            Act::ReadIdxLRead4ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxWExtension2Fetch
            Act::ReadIdxWExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxWIndexIdle1Idle
            Act::ReadIdxWIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIdxWRead3ReadWord
            Act::ReadIdxWRead3ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadImmBExtension1Fetch
            Act::ReadImmBExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadImmLExtension1Fetch
            Act::ReadImmLExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadImmLExtension2Fetch
            Act::ReadImmLExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S2, false),
            // tablegen: ReadImmWExtension1Fetch
            Act::ReadImmWExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIndBRead1ReadByte
            Act::ReadIndBRead1ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIndLRead1ReadHigh
            Act::ReadIndLRead1ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIndLRead2ReadLow
            Act::ReadIndLRead2ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadIndWRead1ReadWord
            Act::ReadIndWRead1ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcDispBExtension1Fetch
            Act::ReadPcDispBExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcDispBRead2ProgramByte
            Act::ReadPcDispBRead2ProgramByte => {
                self.ea_read(entry, uop.kind, EaReadStep::S1, false)
            }
            // tablegen: ReadPcDispLExtension1Fetch
            Act::ReadPcDispLExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcDispLRead2ProgramHigh
            Act::ReadPcDispLRead2ProgramHigh => {
                self.ea_read(entry, uop.kind, EaReadStep::S1, false)
            }
            // tablegen: ReadPcDispLRead3ProgramLow
            Act::ReadPcDispLRead3ProgramLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcDispWExtension1Fetch
            Act::ReadPcDispWExtension1Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcDispWRead2ProgramWord
            Act::ReadPcDispWRead2ProgramWord => {
                self.ea_read(entry, uop.kind, EaReadStep::S1, false)
            }
            // tablegen: ReadPcIdxBExtension2Fetch
            Act::ReadPcIdxBExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxBIndexIdle1Idle
            Act::ReadPcIdxBIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxBRead3ProgramByte
            Act::ReadPcIdxBRead3ProgramByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxLExtension2Fetch
            Act::ReadPcIdxLExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxLIndexIdle1Idle
            Act::ReadPcIdxLIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxLRead3ProgramHigh
            Act::ReadPcIdxLRead3ProgramHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxLRead4ProgramLow
            Act::ReadPcIdxLRead4ProgramLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxWExtension2Fetch
            Act::ReadPcIdxWExtension2Fetch => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxWIndexIdle1Idle
            Act::ReadPcIdxWIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPcIdxWRead3ProgramWord
            Act::ReadPcIdxWRead3ProgramWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPostBRead1ReadByte
            Act::ReadPostBRead1ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPostLRead1ReadHigh
            Act::ReadPostLRead1ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPostLRead2ReadLow
            Act::ReadPostLRead2ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPostWRead1ReadWord
            Act::ReadPostWRead1ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreBIndexIdle1Idle
            Act::ReadPreBIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreBRead2ReadByte
            Act::ReadPreBRead2ReadByte => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreLIndexIdle1Idle
            Act::ReadPreLIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreLRead2ReadHigh
            Act::ReadPreLRead2ReadHigh => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreLRead3ReadLow
            Act::ReadPreLRead3ReadLow => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreWIndexIdle1Idle
            Act::ReadPreWIndexIdle1Idle => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ReadPreWRead2ReadWord
            Act::ReadPreWRead2ReadWord => self.ea_read(entry, uop.kind, EaReadStep::S1, false),
            // tablegen: ResetStep1Idle
            Act::ResetStep1Idle => Cond::Next,
            // tablegen: ResetStep2Pin
            Act::ResetStep2Pin => self.drive_reset(true),
            // tablegen: ResetStep64Pin
            Act::ResetStep64Pin => self.drive_reset(false),
            // tablegen: ResetStep65Fetch
            Act::ResetStep65Fetch => Cond::Next,
            // tablegen: ResetWaitIdle
            Act::ResetWaitIdle => Cond::Next,
            // tablegen: RolImmIterationIdleSelectCountMoreCountDone
            Act::RolImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RolImmStep1Fetch
            Act::RolImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: RolImmStep2Idle
            Act::RolImmStep2Idle => Cond::Next,
            // tablegen: RolImmStep3Idle
            Act::RolImmStep3Idle => Cond::Next,
            // tablegen: RolMemStep1Fetch
            Act::RolMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: RolMemStep2WriteWord
            Act::RolMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: RolRegIterationIdleSelectCountMoreCountDone
            Act::RolRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RolRegStep1Fetch
            Act::RolRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: RolRegStep2Idle
            Act::RolRegStep2Idle => Cond::Next,
            // tablegen: RolRegStep2IdleSelectCountEnterCountSkip
            Act::RolRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RolRegStep3IdleSelectCountEnterCountSkip
            Act::RolRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RorImmIterationIdleSelectCountMoreCountDone
            Act::RorImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RorImmStep1Fetch
            Act::RorImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: RorImmStep2Idle
            Act::RorImmStep2Idle => Cond::Next,
            // tablegen: RorImmStep3Idle
            Act::RorImmStep3Idle => Cond::Next,
            // tablegen: RorMemStep1Fetch
            Act::RorMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: RorMemStep2WriteWord
            Act::RorMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: RorRegIterationIdleSelectCountMoreCountDone
            Act::RorRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RorRegStep1Fetch
            Act::RorRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: RorRegStep2Idle
            Act::RorRegStep2Idle => Cond::Next,
            // tablegen: RorRegStep2IdleSelectCountEnterCountSkip
            Act::RorRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RorRegStep3IdleSelectCountEnterCountSkip
            Act::RorRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RoxlImmIterationIdleSelectCountMoreCountDone
            Act::RoxlImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RoxlImmStep1Fetch
            Act::RoxlImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: RoxlImmStep2Idle
            Act::RoxlImmStep2Idle => Cond::Next,
            // tablegen: RoxlImmStep3Idle
            Act::RoxlImmStep3Idle => Cond::Next,
            // tablegen: RoxlMemStep1Fetch
            Act::RoxlMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: RoxlMemStep2WriteWord
            Act::RoxlMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: RoxlRegIterationIdleSelectCountMoreCountDone
            Act::RoxlRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RoxlRegStep1Fetch
            Act::RoxlRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: RoxlRegStep2Idle
            Act::RoxlRegStep2Idle => Cond::Next,
            // tablegen: RoxlRegStep2IdleSelectCountEnterCountSkip
            Act::RoxlRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RoxlRegStep3IdleSelectCountEnterCountSkip
            Act::RoxlRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RoxrImmIterationIdleSelectCountMoreCountDone
            Act::RoxrImmIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RoxrImmStep1Fetch
            Act::RoxrImmStep1Fetch => self.shift_start(entry, false),
            // tablegen: RoxrImmStep2Idle
            Act::RoxrImmStep2Idle => Cond::Next,
            // tablegen: RoxrImmStep3Idle
            Act::RoxrImmStep3Idle => Cond::Next,
            // tablegen: RoxrMemStep1Fetch
            Act::RoxrMemStep1Fetch => self.shift_start(entry, true),
            // tablegen: RoxrMemStep2WriteWord
            Act::RoxrMemStep2WriteWord => self.shift_write(uop.kind),
            // tablegen: RoxrRegIterationIdleSelectCountMoreCountDone
            Act::RoxrRegIterationIdleSelectCountMoreCountDone => self.count_next(),
            // tablegen: RoxrRegStep1Fetch
            Act::RoxrRegStep1Fetch => self.shift_start(entry, false),
            // tablegen: RoxrRegStep2Idle
            Act::RoxrRegStep2Idle => Cond::Next,
            // tablegen: RoxrRegStep2IdleSelectCountEnterCountSkip
            Act::RoxrRegStep2IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RoxrRegStep3IdleSelectCountEnterCountSkip
            Act::RoxrRegStep3IdleSelectCountEnterCountSkip => self.count_enter(),
            // tablegen: RteStep1SupervisorReadWord
            Act::RteStep1SupervisorReadWord => self.return_pc(ReturnStep::S1, true, true),
            // tablegen: RteStep2SupervisorReadWord
            Act::RteStep2SupervisorReadWord => self.return_pc(ReturnStep::S2, true, true),
            // tablegen: RteStep3SupervisorReadWord
            Act::RteStep3SupervisorReadWord => self.return_pc(ReturnStep::S3, true, true),
            // tablegen: RteStep4Fetch
            Act::RteStep4Fetch => self.return_pc(ReturnStep::S4, true, true),
            // tablegen: RteStep5Fetch
            Act::RteStep5Fetch => self.return_pc(ReturnStep::S5, true, true),
            // tablegen: RtrStep1ReadWord
            Act::RtrStep1ReadWord => self.return_pc(ReturnStep::S1, true, false),
            // tablegen: RtrStep2ReadHigh
            Act::RtrStep2ReadHigh => self.return_pc(ReturnStep::S2, true, false),
            // tablegen: RtrStep3ReadLow
            Act::RtrStep3ReadLow => self.return_pc(ReturnStep::S3, true, false),
            // tablegen: RtrStep4Fetch
            Act::RtrStep4Fetch => self.return_pc(ReturnStep::S4, true, false),
            // tablegen: RtrStep5Fetch
            Act::RtrStep5Fetch => self.return_pc(ReturnStep::S5, true, false),
            // tablegen: RtsStep1ReadHigh
            Act::RtsStep1ReadHigh => self.return_pc(ReturnStep::S1, false, false),
            // tablegen: RtsStep2ReadLow
            Act::RtsStep2ReadLow => self.return_pc(ReturnStep::S2, false, false),
            // tablegen: RtsStep3Fetch
            Act::RtsStep3Fetch => self.return_pc(ReturnStep::S3, false, false),
            // tablegen: RtsStep4Fetch
            Act::RtsStep4Fetch => self.return_pc(ReturnStep::S4, false, false),
            // tablegen: SbcdPreStep1Idle
            Act::SbcdPreStep1Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Sbcd, true)
            }
            // tablegen: SbcdPreStep2ReadByte
            Act::SbcdPreStep2ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Sbcd, true)
            }
            // tablegen: SbcdPreStep3ReadByte
            Act::SbcdPreStep3ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Sbcd, true)
            }
            // tablegen: SbcdPreStep4Fetch
            Act::SbcdPreStep4Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Sbcd, true)
            }
            // tablegen: SbcdPreStep5WriteByte
            Act::SbcdPreStep5WriteByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Sbcd, true)
            }
            // tablegen: SbcdRegStep1Fetch
            Act::SbcdRegStep1Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Sbcd, false)
            }
            // tablegen: SbcdRegStep2Idle
            Act::SbcdRegStep2Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Sbcd, false)
            }
            // tablegen: SccStep1Fetch
            Act::SccStep1Fetch => self.scc(entry, uop.kind, false),
            // tablegen: SccStep1FetchSelectFalseTrue
            Act::SccStep1FetchSelectFalseTrue => self.scc(entry, uop.kind, true),
            // tablegen: SccStep2Idle
            Act::SccStep2Idle => self.scc(entry, uop.kind, false),
            // tablegen: SccStep2WriteByte
            Act::SccStep2WriteByte => self.scc(entry, uop.kind, false),
            // tablegen: StopStep1Idle
            Act::StopStep1Idle => Cond::Next,
            // tablegen: StopStep2StopEnter
            Act::StopStep2StopEnter => {
                self.commit_flags = Some(self.irc);
                Cond::Next
            }
            // tablegen: SubFromDnStep1Fetch
            Act::SubFromDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::FromDn)
            }
            // tablegen: SubFromDnStep2WriteByte
            Act::SubFromDnStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::FromDn)
            }
            // tablegen: SubFromDnStep2WriteLow
            Act::SubFromDnStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::FromDn)
            }
            // tablegen: SubFromDnStep2WriteWord
            Act::SubFromDnStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::FromDn)
            }
            // tablegen: SubFromDnStep3WriteHigh
            Act::SubFromDnStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::FromDn)
            }
            // tablegen: SubToDnStep1Fetch
            Act::SubToDnStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::ToDn)
            }
            // tablegen: SubToDnStep2Idle
            Act::SubToDnStep2Idle => Cond::Next,
            // tablegen: SubToDnStep3Idle
            Act::SubToDnStep3Idle => Cond::Next,
            // tablegen: SubaStep1Fetch
            Act::SubaStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Address)
            }
            // tablegen: SubaStep2Idle
            Act::SubaStep2Idle => Cond::Next,
            // tablegen: SubaStep3Idle
            Act::SubaStep3Idle => Cond::Next,
            // tablegen: SubiStep1Fetch
            Act::SubiStep1Fetch => self.immediate(entry, uop.kind, ImmediateStep::S1, Op::Sub),
            // tablegen: SubiStep2Fetch
            Act::SubiStep2Fetch => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Sub),
            // tablegen: SubiStep2Idle
            Act::SubiStep2Idle => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Sub),
            // tablegen: SubiStep2ReadByte
            Act::SubiStep2ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Sub),
            // tablegen: SubiStep2ReadWord
            Act::SubiStep2ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S2, Op::Sub),
            // tablegen: SubiStep3Fetch
            Act::SubiStep3Fetch => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Sub),
            // tablegen: SubiStep3Idle
            Act::SubiStep3Idle => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Sub),
            // tablegen: SubiStep3ReadByte
            Act::SubiStep3ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Sub),
            // tablegen: SubiStep3ReadHigh
            Act::SubiStep3ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Sub),
            // tablegen: SubiStep3ReadWord
            Act::SubiStep3ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S3, Op::Sub),
            // tablegen: SubiStep4Fetch
            Act::SubiStep4Fetch => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4Idle
            Act::SubiStep4Idle => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4ReadByte
            Act::SubiStep4ReadByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4ReadHigh
            Act::SubiStep4ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4ReadLow
            Act::SubiStep4ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4ReadWord
            Act::SubiStep4ReadWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4WriteByte
            Act::SubiStep4WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep4WriteWord
            Act::SubiStep4WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S4, Op::Sub),
            // tablegen: SubiStep5Fetch
            Act::SubiStep5Fetch => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep5Idle
            Act::SubiStep5Idle => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep5ReadHigh
            Act::SubiStep5ReadHigh => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep5ReadLow
            Act::SubiStep5ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep5WriteByte
            Act::SubiStep5WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep5WriteWord
            Act::SubiStep5WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S5, Op::Sub),
            // tablegen: SubiStep6Fetch
            Act::SubiStep6Fetch => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Sub),
            // tablegen: SubiStep6ReadLow
            Act::SubiStep6ReadLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Sub),
            // tablegen: SubiStep6WriteByte
            Act::SubiStep6WriteByte => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Sub),
            // tablegen: SubiStep6WriteLow
            Act::SubiStep6WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Sub),
            // tablegen: SubiStep6WriteWord
            Act::SubiStep6WriteWord => self.immediate(entry, uop.kind, ImmediateStep::S6, Op::Sub),
            // tablegen: SubiStep7Fetch
            Act::SubiStep7Fetch => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Sub),
            // tablegen: SubiStep7WriteHigh
            Act::SubiStep7WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Sub),
            // tablegen: SubiStep7WriteLow
            Act::SubiStep7WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S7, Op::Sub),
            // tablegen: SubiStep8WriteHigh
            Act::SubiStep8WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Sub),
            // tablegen: SubiStep8WriteLow
            Act::SubiStep8WriteLow => self.immediate(entry, uop.kind, ImmediateStep::S8, Op::Sub),
            // tablegen: SubiStep9WriteHigh
            Act::SubiStep9WriteHigh => self.immediate(entry, uop.kind, ImmediateStep::S9, Op::Sub),
            // tablegen: SubqStep1Fetch
            Act::SubqStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Quick)
            }
            // tablegen: SubqStep2Idle
            Act::SubqStep2Idle => Cond::Next,
            // tablegen: SubqStep2WriteByte
            Act::SubqStep2WriteByte => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Quick)
            }
            // tablegen: SubqStep2WriteLow
            Act::SubqStep2WriteLow => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Quick)
            }
            // tablegen: SubqStep2WriteWord
            Act::SubqStep2WriteWord => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Quick)
            }
            // tablegen: SubqStep3Idle
            Act::SubqStep3Idle => Cond::Next,
            // tablegen: SubqStep3WriteHigh
            Act::SubqStep3WriteHigh => {
                self.arithmetic(entry, uop.kind, Op::Sub, ArithmeticDirection::Quick)
            }
            // tablegen: SubxPreStep1Idle
            Act::SubxPreStep1Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Subx, true)
            }
            // tablegen: SubxPreStep2ReadByte
            Act::SubxPreStep2ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Subx, true)
            }
            // tablegen: SubxPreStep2ReadLow
            Act::SubxPreStep2ReadLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Subx, true)
            }
            // tablegen: SubxPreStep2ReadWord
            Act::SubxPreStep2ReadWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Subx, true)
            }
            // tablegen: SubxPreStep3ReadByte
            Act::SubxPreStep3ReadByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Subx, true)
            }
            // tablegen: SubxPreStep3ReadHigh
            Act::SubxPreStep3ReadHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Subx, true)
            }
            // tablegen: SubxPreStep3ReadWord
            Act::SubxPreStep3ReadWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Subx, true)
            }
            // tablegen: SubxPreStep4Fetch
            Act::SubxPreStep4Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Subx, true)
            }
            // tablegen: SubxPreStep4ReadLow
            Act::SubxPreStep4ReadLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S4, Op::Subx, true)
            }
            // tablegen: SubxPreStep5ReadHigh
            Act::SubxPreStep5ReadHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Subx, true)
            }
            // tablegen: SubxPreStep5WriteByte
            Act::SubxPreStep5WriteByte => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Subx, true)
            }
            // tablegen: SubxPreStep5WriteWord
            Act::SubxPreStep5WriteWord => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S5, Op::Subx, true)
            }
            // tablegen: SubxPreStep6WriteLow
            Act::SubxPreStep6WriteLow => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S6, Op::Subx, true)
            }
            // tablegen: SubxPreStep7Fetch
            Act::SubxPreStep7Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S7, Op::Subx, true)
            }
            // tablegen: SubxPreStep8WriteHigh
            Act::SubxPreStep8WriteHigh => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S8, Op::Subx, true)
            }
            // tablegen: SubxRegStep1Fetch
            Act::SubxRegStep1Fetch => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S1, Op::Subx, false)
            }
            // tablegen: SubxRegStep2Idle
            Act::SubxRegStep2Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S2, Op::Subx, false)
            }
            // tablegen: SubxRegStep3Idle
            Act::SubxRegStep3Idle => {
                self.extend_pair(entry.size, uop.kind, ExtendStep::S3, Op::Subx, false)
            }
            // tablegen: SwapStep1Fetch
            Act::SwapStep1Fetch => self.extend(Size::Long, true),
            // tablegen: TasStep1Fetch
            Act::TasStep1Fetch => self.tas(entry, uop.kind, TasStep::S1),
            // tablegen: TasStep1Idle
            Act::TasStep1Idle => self.tas(entry, uop.kind, TasStep::S1),
            // tablegen: TasStep1RmwRead
            Act::TasStep1RmwRead => self.tas(entry, uop.kind, TasStep::S1),
            // tablegen: TasStep2Fetch
            Act::TasStep2Fetch => self.tas(entry, uop.kind, TasStep::S2),
            // tablegen: TasStep2RmwIdle
            Act::TasStep2RmwIdle => self.tas(entry, uop.kind, TasStep::S2),
            // tablegen: TasStep2RmwRead
            Act::TasStep2RmwRead => self.tas(entry, uop.kind, TasStep::S2),
            // tablegen: TasStep3RmwIdle
            Act::TasStep3RmwIdle => self.tas(entry, uop.kind, TasStep::S3),
            // tablegen: TasStep3RmwRead
            Act::TasStep3RmwRead => self.tas(entry, uop.kind, TasStep::S3),
            // tablegen: TasStep3RmwWrite
            Act::TasStep3RmwWrite => self.tas(entry, uop.kind, TasStep::S3),
            // tablegen: TasStep4Fetch
            Act::TasStep4Fetch => self.tas(entry, uop.kind, TasStep::S4),
            // tablegen: TasStep4RmwIdle
            Act::TasStep4RmwIdle => self.tas(entry, uop.kind, TasStep::S4),
            // tablegen: TasStep4RmwWrite
            Act::TasStep4RmwWrite => self.tas(entry, uop.kind, TasStep::S4),
            // tablegen: TasStep5Fetch
            Act::TasStep5Fetch => self.tas(entry, uop.kind, TasStep::S5),
            // tablegen: TasStep5RmwWrite
            Act::TasStep5RmwWrite => self.tas(entry, uop.kind, TasStep::S5),
            // tablegen: TasStep6Fetch
            Act::TasStep6Fetch => self.tas(entry, uop.kind, TasStep::S6),
            // tablegen: ToCcrStep1Idle
            Act::ToCcrStep1Idle => Cond::Next,
            // tablegen: ToCcrStep2Idle
            Act::ToCcrStep2Idle => {
                self.load_status(self.source(entry) as u16, false);
                Cond::Next
            }
            // tablegen: ToCcrStep3Fetch
            Act::ToCcrStep3Fetch => Cond::Next,
            // tablegen: ToCcrStep4Fetch
            Act::ToCcrStep4Fetch => Cond::Next,
            // tablegen: ToSrStep1Idle
            Act::ToSrStep1Idle => Cond::Next,
            // tablegen: ToSrStep2Idle
            Act::ToSrStep2Idle => {
                self.load_status(self.source(entry) as u16, true);
                Cond::Next
            }
            // tablegen: ToSrStep3Fetch
            Act::ToSrStep3Fetch => Cond::Next,
            // tablegen: ToSrStep4Fetch
            Act::ToSrStep4Fetch => Cond::Next,
            // tablegen: TrapStep10Fetch
            Act::TrapStep10Fetch => Cond::Next,
            // tablegen: TrapStep1Idle
            Act::TrapStep1Idle => self.software_trap(),
            // tablegen: TrapStep2Idle
            Act::TrapStep2Idle => Cond::Next,
            // tablegen: TrapStep3FramePcLow
            Act::TrapStep3FramePcLow => self.frame(uop.kind),
            // tablegen: TrapStep4FrameSr
            Act::TrapStep4FrameSr => self.frame(uop.kind),
            // tablegen: TrapStep5FramePcHigh
            Act::TrapStep5FramePcHigh => self.frame(uop.kind),
            // tablegen: TrapStep6VectorHigh
            Act::TrapStep6VectorHigh => self.vector_word(true),
            // tablegen: TrapStep7VectorLow
            Act::TrapStep7VectorLow => self.vector_word(false),
            // tablegen: TrapStep8Fetch
            Act::TrapStep8Fetch => Cond::Next,
            // tablegen: TrapStep9Idle
            Act::TrapStep9Idle => Cond::Next,
            // tablegen: TrapvStep1Fetch
            Act::TrapvStep1Fetch => Cond::Next,
            // tablegen: TrapvStep1SupervisorFetch
            Act::TrapvStep1SupervisorFetch => self.overflow_trap(),
            // tablegen: TrapvStep2FramePcLow
            Act::TrapvStep2FramePcLow => self.frame(uop.kind),
            // tablegen: TrapvStep3FrameSr
            Act::TrapvStep3FrameSr => self.frame(uop.kind),
            // tablegen: TrapvStep4FramePcHigh
            Act::TrapvStep4FramePcHigh => self.frame(uop.kind),
            // tablegen: TrapvStep5VectorHigh
            Act::TrapvStep5VectorHigh => self.vector_word(true),
            // tablegen: TrapvStep6VectorLow
            Act::TrapvStep6VectorLow => self.vector_word(false),
            // tablegen: TrapvStep7Fetch
            Act::TrapvStep7Fetch => Cond::Next,
            // tablegen: TrapvStep8Idle
            Act::TrapvStep8Idle => Cond::Next,
            // tablegen: TrapvStep9Fetch
            Act::TrapvStep9Fetch => Cond::Next,
            // tablegen: TstStep1Fetch
            Act::TstStep1Fetch => {
                self.arithmetic(entry, uop.kind, Op::Tst, ArithmeticDirection::Unary)
            }
            // tablegen: UnlkStep1ReadHigh
            Act::UnlkStep1ReadHigh => self.unlk(UnlkStep::S1),
            // tablegen: UnlkStep2ReadLow
            Act::UnlkStep2ReadLow => self.unlk(UnlkStep::S2),
            // tablegen: UnlkStep3Fetch
            Act::UnlkStep3Fetch => self.unlk(UnlkStep::S3),
            // tablegen: end
        }
    }
}
