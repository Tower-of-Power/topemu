// SPDX-License-Identifier: MPL-2.0
use crate::Act;
use crate::alu::{ByteAlu, Cb, Rotate, WordAlu};

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum Op {
    Byte(ByteAlu),
    Word(WordAlu),
    Cb(Cb),
    RotateA(Rotate),
    BlockCompare,
    BlockInput,
    BlockOutput,
    BlockTransfer,
    Call,
    Ccf,
    Cpl,
    Daa,
    DecByte,
    DecWord,
    Di,
    Djnz,
    Ei,
    ExchangeAf,
    ExchangeDeHl,
    ExchangeStack,
    Exx,
    Halt,
    HaltIdle,
    Im,
    Im0Rst,
    Im1,
    Im2,
    InBc,
    InImmediate,
    IncByte,
    IncWord,
    IndexCb,
    Jp,
    Jr,
    LoadAToSpecial,
    LoadByte,
    LoadSpecialToA,
    LoadStackPointer,
    LoadWord,
    Neg,
    Nmi,
    Nop,
    OutBc,
    OutImmediate,
    Pop,
    Prefix,
    Push,
    Reset,
    Ret,
    RetConditional,
    ReturnInterrupt,
    Rld,
    Rrd,
    Rst,
    Scf,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(super) enum Phase {
    AluHigh,
    AluLow,
    Assert,
    BlockDestination,
    BlockSource,
    Compare,
    Data,
    DataHigh,
    DataLow,
    Displacement,
    DummyOpcode,
    ExchangeWriteFirst,
    ExchangeWriteSecond,
    IgnoreVector,
    Immediate,
    ImmediateHigh,
    ImmediateLow,
    IndexAddress,
    IndexedOpcode,
    Opcode,
    PortData,
    PortStore,
    PrefixByte,
    PushHigh,
    PushLow,
    RelativeOffset,
    RelativeTarget,
    Rewind,
    RotateDigits,
    StackHigh,
    StackLow,
    Store,
    StoreHigh,
    StoreLow,
    VectorByte,
    VectorHigh,
    VectorLow,
    StackPointerLow,
    StackPointerHigh,
    SelectCall,
    SelectReturn,
    SelectRelative,
    SelectCompare,
    SelectTransfer,
    SelectInput,
    SelectOutput,
}

/// The generated action binds an operation to its phase in the bus sequence.
#[derive(Clone, Copy)]
pub(super) struct Action(pub(super) Op, pub(super) Phase);

impl From<Act> for Action {
    // Each tablegen marker seals a distinct action revision.
    #[allow(clippy::match_same_arms, clippy::too_many_lines)]
    fn from(act: Act) -> Self {
        match act {
            // tablegen: AdcByteDataStep2
            Act::AdcByteDataStep2 => Self(Op::Byte(ByteAlu::Adc), Phase::Data),
            // tablegen: AdcByteDataStep4
            Act::AdcByteDataStep4 => Self(Op::Byte(ByteAlu::Adc), Phase::Data),
            // tablegen: AdcByteDisplacementStep2
            Act::AdcByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Adc), Phase::Displacement),
            // tablegen: AdcByteImmediateStep2
            Act::AdcByteImmediateStep2 => Self(Op::Byte(ByteAlu::Adc), Phase::Immediate),
            // tablegen: AdcByteIndexAddressStep3
            Act::AdcByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Adc), Phase::IndexAddress),
            // tablegen: AdcByteOpcodeStep1
            Act::AdcByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Adc), Phase::Opcode),
            // tablegen: AdcWordAluHighStep3
            Act::AdcWordAluHighStep3 => Self(Op::Word(WordAlu::Adc), Phase::AluHigh),
            // tablegen: AdcWordAluLowStep2
            Act::AdcWordAluLowStep2 => Self(Op::Word(WordAlu::Adc), Phase::AluLow),
            // tablegen: AdcWordOpcodeStep1
            Act::AdcWordOpcodeStep1 => Self(Op::Word(WordAlu::Adc), Phase::Opcode),
            // tablegen: AddByteDataStep2
            Act::AddByteDataStep2 => Self(Op::Byte(ByteAlu::Add), Phase::Data),
            // tablegen: AddByteDataStep4
            Act::AddByteDataStep4 => Self(Op::Byte(ByteAlu::Add), Phase::Data),
            // tablegen: AddByteDisplacementStep2
            Act::AddByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Add), Phase::Displacement),
            // tablegen: AddByteImmediateStep2
            Act::AddByteImmediateStep2 => Self(Op::Byte(ByteAlu::Add), Phase::Immediate),
            // tablegen: AddByteIndexAddressStep3
            Act::AddByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Add), Phase::IndexAddress),
            // tablegen: AddByteOpcodeStep1
            Act::AddByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Add), Phase::Opcode),
            // tablegen: AddWordAluHighStep3
            Act::AddWordAluHighStep3 => Self(Op::Word(WordAlu::Add), Phase::AluHigh),
            // tablegen: AddWordAluLowStep2
            Act::AddWordAluLowStep2 => Self(Op::Word(WordAlu::Add), Phase::AluLow),
            // tablegen: AddWordOpcodeStep1
            Act::AddWordOpcodeStep1 => Self(Op::Word(WordAlu::Add), Phase::Opcode),
            // tablegen: AndByteDataStep2
            Act::AndByteDataStep2 => Self(Op::Byte(ByteAlu::And), Phase::Data),
            // tablegen: AndByteDataStep4
            Act::AndByteDataStep4 => Self(Op::Byte(ByteAlu::And), Phase::Data),
            // tablegen: AndByteDisplacementStep2
            Act::AndByteDisplacementStep2 => Self(Op::Byte(ByteAlu::And), Phase::Displacement),
            // tablegen: AndByteImmediateStep2
            Act::AndByteImmediateStep2 => Self(Op::Byte(ByteAlu::And), Phase::Immediate),
            // tablegen: AndByteIndexAddressStep3
            Act::AndByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::And), Phase::IndexAddress),
            // tablegen: AndByteOpcodeStep1
            Act::AndByteOpcodeStep1 => Self(Op::Byte(ByteAlu::And), Phase::Opcode),
            // tablegen: BitDataStep2
            Act::BitDataStep2 => Self(Op::Cb(Cb::Bit), Phase::Data),
            // tablegen: BitIndexedOpcodeStep1
            Act::BitIndexedOpcodeStep1 => Self(Op::Cb(Cb::Bit), Phase::IndexedOpcode),
            // tablegen: BitOpcodeStep1
            Act::BitOpcodeStep1 => Self(Op::Cb(Cb::Bit), Phase::Opcode),
            // tablegen: BlockCompareBlockSourceStep2
            Act::BlockCompareBlockSourceStep2 => Self(Op::BlockCompare, Phase::BlockSource),
            // tablegen: BlockCompareCompareStep3
            Act::BlockCompareCompareStep3 => Self(Op::BlockCompare, Phase::Compare),
            // tablegen: BlockCompareCompareStep3Select
            Act::BlockCompareCompareStep3Select => Self(Op::BlockCompare, Phase::SelectCompare),
            // tablegen: BlockCompareOpcodeStep1
            Act::BlockCompareOpcodeStep1 => Self(Op::BlockCompare, Phase::Opcode),
            // tablegen: BlockCompareRewindStep4
            Act::BlockCompareRewindStep4 => Self(Op::BlockCompare, Phase::Rewind),
            // tablegen: BlockInputBlockDestinationStep3
            Act::BlockInputBlockDestinationStep3 => Self(Op::BlockInput, Phase::BlockDestination),
            // tablegen: BlockInputBlockDestinationStep3Select
            Act::BlockInputBlockDestinationStep3Select => Self(Op::BlockInput, Phase::SelectInput),
            // tablegen: BlockInputOpcodeStep1
            Act::BlockInputOpcodeStep1 => Self(Op::BlockInput, Phase::Opcode),
            // tablegen: BlockInputPortDataStep2
            Act::BlockInputPortDataStep2 => Self(Op::BlockInput, Phase::PortData),
            // tablegen: BlockInputRewindStep4
            Act::BlockInputRewindStep4 => Self(Op::BlockInput, Phase::Rewind),
            // tablegen: BlockOutputBlockSourceStep2
            Act::BlockOutputBlockSourceStep2 => Self(Op::BlockOutput, Phase::BlockSource),
            // tablegen: BlockOutputOpcodeStep1
            Act::BlockOutputOpcodeStep1 => Self(Op::BlockOutput, Phase::Opcode),
            // tablegen: BlockOutputPortStoreStep3
            Act::BlockOutputPortStoreStep3 => Self(Op::BlockOutput, Phase::PortStore),
            // tablegen: BlockOutputPortStoreStep3Select
            Act::BlockOutputPortStoreStep3Select => Self(Op::BlockOutput, Phase::SelectOutput),
            // tablegen: BlockOutputRewindStep4
            Act::BlockOutputRewindStep4 => Self(Op::BlockOutput, Phase::Rewind),
            // tablegen: BlockTransferBlockDestinationStep3
            Act::BlockTransferBlockDestinationStep3 => {
                Self(Op::BlockTransfer, Phase::BlockDestination)
            }
            // tablegen: BlockTransferBlockDestinationStep3Select
            Act::BlockTransferBlockDestinationStep3Select => {
                Self(Op::BlockTransfer, Phase::SelectTransfer)
            }
            // tablegen: BlockTransferBlockSourceStep2
            Act::BlockTransferBlockSourceStep2 => Self(Op::BlockTransfer, Phase::BlockSource),
            // tablegen: BlockTransferOpcodeStep1
            Act::BlockTransferOpcodeStep1 => Self(Op::BlockTransfer, Phase::Opcode),
            // tablegen: BlockTransferRewindStep4
            Act::BlockTransferRewindStep4 => Self(Op::BlockTransfer, Phase::Rewind),
            // tablegen: CallImmediateHighStep3
            Act::CallImmediateHighStep3 => Self(Op::Call, Phase::ImmediateHigh),
            // tablegen: CallImmediateLowStep2
            Act::CallImmediateLowStep2 => Self(Op::Call, Phase::ImmediateLow),
            // tablegen: CallImmediateLowStep2Select
            Act::CallImmediateLowStep2Select => Self(Op::Call, Phase::SelectCall),
            // tablegen: CallOpcodeStep1
            Act::CallOpcodeStep1 => Self(Op::Call, Phase::Opcode),
            // tablegen: CallPushHighStep4
            Act::CallPushHighStep4 => Self(Op::Call, Phase::PushHigh),
            // tablegen: CallPushLowStep5
            Act::CallPushLowStep5 => Self(Op::Call, Phase::PushLow),
            // tablegen: CcfOpcodeStep1
            Act::CcfOpcodeStep1 => Self(Op::Ccf, Phase::Opcode),
            // tablegen: CpByteDataStep2
            Act::CpByteDataStep2 => Self(Op::Byte(ByteAlu::Cp), Phase::Data),
            // tablegen: CpByteDataStep4
            Act::CpByteDataStep4 => Self(Op::Byte(ByteAlu::Cp), Phase::Data),
            // tablegen: CpByteDisplacementStep2
            Act::CpByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Cp), Phase::Displacement),
            // tablegen: CpByteImmediateStep2
            Act::CpByteImmediateStep2 => Self(Op::Byte(ByteAlu::Cp), Phase::Immediate),
            // tablegen: CpByteIndexAddressStep3
            Act::CpByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Cp), Phase::IndexAddress),
            // tablegen: CpByteOpcodeStep1
            Act::CpByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Cp), Phase::Opcode),
            // tablegen: CplOpcodeStep1
            Act::CplOpcodeStep1 => Self(Op::Cpl, Phase::Opcode),
            // tablegen: DaaOpcodeStep1
            Act::DaaOpcodeStep1 => Self(Op::Daa, Phase::Opcode),
            // tablegen: DecByteDataStep2
            Act::DecByteDataStep2 => Self(Op::DecByte, Phase::Data),
            // tablegen: DecByteDataStep4
            Act::DecByteDataStep4 => Self(Op::DecByte, Phase::Data),
            // tablegen: DecByteDisplacementStep2
            Act::DecByteDisplacementStep2 => Self(Op::DecByte, Phase::Displacement),
            // tablegen: DecByteIndexAddressStep3
            Act::DecByteIndexAddressStep3 => Self(Op::DecByte, Phase::IndexAddress),
            // tablegen: DecByteOpcodeStep1
            Act::DecByteOpcodeStep1 => Self(Op::DecByte, Phase::Opcode),
            // tablegen: DecByteStoreStep3
            Act::DecByteStoreStep3 => Self(Op::DecByte, Phase::Store),
            // tablegen: DecByteStoreStep5
            Act::DecByteStoreStep5 => Self(Op::DecByte, Phase::Store),
            // tablegen: DecWordOpcodeStep1
            Act::DecWordOpcodeStep1 => Self(Op::DecWord, Phase::Opcode),
            // tablegen: DiOpcodeStep1
            Act::DiOpcodeStep1 => Self(Op::Di, Phase::Opcode),
            // tablegen: DjnzOpcodeStep1
            Act::DjnzOpcodeStep1 => Self(Op::Djnz, Phase::Opcode),
            // tablegen: DjnzRelativeOffsetStep2Select
            Act::DjnzRelativeOffsetStep2Select => Self(Op::Djnz, Phase::SelectRelative),
            // tablegen: DjnzRelativeTargetStep3
            Act::DjnzRelativeTargetStep3 => Self(Op::Djnz, Phase::RelativeTarget),
            // tablegen: EiOpcodeStep1
            Act::EiOpcodeStep1 => Self(Op::Ei, Phase::Opcode),
            // tablegen: ExchangeAfOpcodeStep1
            Act::ExchangeAfOpcodeStep1 => Self(Op::ExchangeAf, Phase::Opcode),
            // tablegen: ExchangeDeHlOpcodeStep1
            Act::ExchangeDeHlOpcodeStep1 => Self(Op::ExchangeDeHl, Phase::Opcode),
            // tablegen: ExchangeStackExchangeWriteFirstStep4
            Act::ExchangeStackExchangeWriteFirstStep4 => {
                Self(Op::ExchangeStack, Phase::ExchangeWriteFirst)
            }
            // tablegen: ExchangeStackExchangeWriteSecondStep5
            Act::ExchangeStackExchangeWriteSecondStep5 => {
                Self(Op::ExchangeStack, Phase::ExchangeWriteSecond)
            }
            // tablegen: ExchangeStackOpcodeStep1
            Act::ExchangeStackOpcodeStep1 => Self(Op::ExchangeStack, Phase::Opcode),
            // tablegen: ExchangeStackStackHighStep3
            Act::ExchangeStackStackHighStep3 => Self(Op::ExchangeStack, Phase::StackHigh),
            // tablegen: ExchangeStackStackLowStep2
            Act::ExchangeStackStackLowStep2 => Self(Op::ExchangeStack, Phase::StackLow),
            // tablegen: ExxOpcodeStep1
            Act::ExxOpcodeStep1 => Self(Op::Exx, Phase::Opcode),
            // tablegen: HaltIdleDummyOpcodeStep1
            Act::HaltIdleDummyOpcodeStep1 => Self(Op::HaltIdle, Phase::DummyOpcode),
            // tablegen: HaltOpcodeStep1
            Act::HaltOpcodeStep1 => Self(Op::Halt, Phase::Opcode),
            // tablegen: Im0RstPushHighStep2
            Act::Im0RstPushHighStep2 => Self(Op::Im0Rst, Phase::PushHigh),
            // tablegen: Im0RstPushLowStep3
            Act::Im0RstPushLowStep3 => Self(Op::Im0Rst, Phase::PushLow),
            // tablegen: Im0RstVectorByteStep1
            Act::Im0RstVectorByteStep1 => Self(Op::Im0Rst, Phase::VectorByte),
            // tablegen: Im1IgnoreVectorStep1
            Act::Im1IgnoreVectorStep1 => Self(Op::Im1, Phase::IgnoreVector),
            // tablegen: Im1PushHighStep2
            Act::Im1PushHighStep2 => Self(Op::Im1, Phase::PushHigh),
            // tablegen: Im1PushLowStep3
            Act::Im1PushLowStep3 => Self(Op::Im1, Phase::PushLow),
            // tablegen: Im2PushHighStep2
            Act::Im2PushHighStep2 => Self(Op::Im2, Phase::PushHigh),
            // tablegen: Im2PushLowStep3
            Act::Im2PushLowStep3 => Self(Op::Im2, Phase::PushLow),
            // tablegen: Im2VectorByteStep1
            Act::Im2VectorByteStep1 => Self(Op::Im2, Phase::VectorByte),
            // tablegen: Im2VectorHighStep5
            Act::Im2VectorHighStep5 => Self(Op::Im2, Phase::VectorHigh),
            // tablegen: Im2VectorLowStep4
            Act::Im2VectorLowStep4 => Self(Op::Im2, Phase::VectorLow),
            // tablegen: ImOpcodeStep1
            Act::ImOpcodeStep1 => Self(Op::Im, Phase::Opcode),
            // tablegen: InBcOpcodeStep1
            Act::InBcOpcodeStep1 => Self(Op::InBc, Phase::Opcode),
            // tablegen: InBcPortDataStep2
            Act::InBcPortDataStep2 => Self(Op::InBc, Phase::PortData),
            // tablegen: InImmediateImmediateStep2
            Act::InImmediateImmediateStep2 => Self(Op::InImmediate, Phase::Immediate),
            // tablegen: InImmediateOpcodeStep1
            Act::InImmediateOpcodeStep1 => Self(Op::InImmediate, Phase::Opcode),
            // tablegen: InImmediatePortDataStep3
            Act::InImmediatePortDataStep3 => Self(Op::InImmediate, Phase::PortData),
            // tablegen: IncByteDataStep2
            Act::IncByteDataStep2 => Self(Op::IncByte, Phase::Data),
            // tablegen: IncByteDataStep4
            Act::IncByteDataStep4 => Self(Op::IncByte, Phase::Data),
            // tablegen: IncByteDisplacementStep2
            Act::IncByteDisplacementStep2 => Self(Op::IncByte, Phase::Displacement),
            // tablegen: IncByteIndexAddressStep3
            Act::IncByteIndexAddressStep3 => Self(Op::IncByte, Phase::IndexAddress),
            // tablegen: IncByteOpcodeStep1
            Act::IncByteOpcodeStep1 => Self(Op::IncByte, Phase::Opcode),
            // tablegen: IncByteStoreStep3
            Act::IncByteStoreStep3 => Self(Op::IncByte, Phase::Store),
            // tablegen: IncByteStoreStep5
            Act::IncByteStoreStep5 => Self(Op::IncByte, Phase::Store),
            // tablegen: IncWordOpcodeStep1
            Act::IncWordOpcodeStep1 => Self(Op::IncWord, Phase::Opcode),
            // tablegen: IndexCbDisplacementStep1
            Act::IndexCbDisplacementStep1 => Self(Op::IndexCb, Phase::Displacement),
            // tablegen: JpImmediateHighStep3
            Act::JpImmediateHighStep3 => Self(Op::Jp, Phase::ImmediateHigh),
            // tablegen: JpImmediateLowStep2
            Act::JpImmediateLowStep2 => Self(Op::Jp, Phase::ImmediateLow),
            // tablegen: JpOpcodeStep1
            Act::JpOpcodeStep1 => Self(Op::Jp, Phase::Opcode),
            // tablegen: JrOpcodeStep1
            Act::JrOpcodeStep1 => Self(Op::Jr, Phase::Opcode),
            // tablegen: JrRelativeOffsetStep2
            Act::JrRelativeOffsetStep2 => Self(Op::Jr, Phase::RelativeOffset),
            // tablegen: JrRelativeOffsetStep2Select
            Act::JrRelativeOffsetStep2Select => Self(Op::Jr, Phase::SelectRelative),
            // tablegen: JrRelativeTargetStep3
            Act::JrRelativeTargetStep3 => Self(Op::Jr, Phase::RelativeTarget),
            // tablegen: LoadAToSpecialOpcodeStep1
            Act::LoadAToSpecialOpcodeStep1 => Self(Op::LoadAToSpecial, Phase::Opcode),
            // tablegen: LoadByteDataStep2
            Act::LoadByteDataStep2 => Self(Op::LoadByte, Phase::Data),
            // tablegen: LoadByteDataStep4
            Act::LoadByteDataStep4 => Self(Op::LoadByte, Phase::Data),
            // tablegen: LoadByteDisplacementStep2
            Act::LoadByteDisplacementStep2 => Self(Op::LoadByte, Phase::Displacement),
            // tablegen: LoadByteImmediateHighStep3
            Act::LoadByteImmediateHighStep3 => Self(Op::LoadByte, Phase::ImmediateHigh),
            // tablegen: LoadByteImmediateLowStep2
            Act::LoadByteImmediateLowStep2 => Self(Op::LoadByte, Phase::ImmediateLow),
            // tablegen: LoadByteImmediateStep2
            Act::LoadByteImmediateStep2 => Self(Op::LoadByte, Phase::Immediate),
            // tablegen: LoadByteImmediateStep3
            Act::LoadByteImmediateStep3 => Self(Op::LoadByte, Phase::Immediate),
            // tablegen: LoadByteIndexAddressStep3
            Act::LoadByteIndexAddressStep3 => Self(Op::LoadByte, Phase::IndexAddress),
            // tablegen: LoadByteOpcodeStep1
            Act::LoadByteOpcodeStep1 => Self(Op::LoadByte, Phase::Opcode),
            // tablegen: LoadByteStoreStep2
            Act::LoadByteStoreStep2 => Self(Op::LoadByte, Phase::Store),
            // tablegen: LoadByteStoreStep3
            Act::LoadByteStoreStep3 => Self(Op::LoadByte, Phase::Store),
            // tablegen: LoadByteStoreStep4
            Act::LoadByteStoreStep4 => Self(Op::LoadByte, Phase::Store),
            // tablegen: LoadSpecialToAOpcodeStep1
            Act::LoadSpecialToAOpcodeStep1 => Self(Op::LoadSpecialToA, Phase::Opcode),
            // tablegen: LoadStackPointerDataStep4
            Act::LoadStackPointerDataStep4 => Self(Op::LoadStackPointer, Phase::StackPointerLow),
            // tablegen: LoadStackPointerDataStep5
            Act::LoadStackPointerDataStep5 => Self(Op::LoadStackPointer, Phase::StackPointerHigh),
            // tablegen: LoadStackPointerImmediateHighStep3
            Act::LoadStackPointerImmediateHighStep3 => {
                Self(Op::LoadStackPointer, Phase::ImmediateHigh)
            }
            // tablegen: LoadStackPointerImmediateLowStep2
            Act::LoadStackPointerImmediateLowStep2 => {
                Self(Op::LoadStackPointer, Phase::ImmediateLow)
            }
            // tablegen: LoadStackPointerOpcodeStep1
            Act::LoadStackPointerOpcodeStep1 => Self(Op::LoadStackPointer, Phase::Opcode),
            // tablegen: LoadWordDataHighStep5
            Act::LoadWordDataHighStep5 => Self(Op::LoadWord, Phase::DataHigh),
            // tablegen: LoadWordDataLowStep4
            Act::LoadWordDataLowStep4 => Self(Op::LoadWord, Phase::DataLow),
            // tablegen: LoadWordImmediateHighStep3
            Act::LoadWordImmediateHighStep3 => Self(Op::LoadWord, Phase::ImmediateHigh),
            // tablegen: LoadWordImmediateLowStep2
            Act::LoadWordImmediateLowStep2 => Self(Op::LoadWord, Phase::ImmediateLow),
            // tablegen: LoadWordOpcodeStep1
            Act::LoadWordOpcodeStep1 => Self(Op::LoadWord, Phase::Opcode),
            // tablegen: LoadWordStoreHighStep5
            Act::LoadWordStoreHighStep5 => Self(Op::LoadWord, Phase::StoreHigh),
            // tablegen: LoadWordStoreLowStep4
            Act::LoadWordStoreLowStep4 => Self(Op::LoadWord, Phase::StoreLow),
            // tablegen: NegOpcodeStep1
            Act::NegOpcodeStep1 => Self(Op::Neg, Phase::Opcode),
            // tablegen: NmiDummyOpcodeStep1
            Act::NmiDummyOpcodeStep1 => Self(Op::Nmi, Phase::DummyOpcode),
            // tablegen: NmiPushHighStep2
            Act::NmiPushHighStep2 => Self(Op::Nmi, Phase::PushHigh),
            // tablegen: NmiPushLowStep3
            Act::NmiPushLowStep3 => Self(Op::Nmi, Phase::PushLow),
            // tablegen: NopOpcodeStep1
            Act::NopOpcodeStep1 => Self(Op::Nop, Phase::Opcode),
            // tablegen: OrByteDataStep2
            Act::OrByteDataStep2 => Self(Op::Byte(ByteAlu::Or), Phase::Data),
            // tablegen: OrByteDataStep4
            Act::OrByteDataStep4 => Self(Op::Byte(ByteAlu::Or), Phase::Data),
            // tablegen: OrByteDisplacementStep2
            Act::OrByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Or), Phase::Displacement),
            // tablegen: OrByteImmediateStep2
            Act::OrByteImmediateStep2 => Self(Op::Byte(ByteAlu::Or), Phase::Immediate),
            // tablegen: OrByteIndexAddressStep3
            Act::OrByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Or), Phase::IndexAddress),
            // tablegen: OrByteOpcodeStep1
            Act::OrByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Or), Phase::Opcode),
            // tablegen: OutBcOpcodeStep1
            Act::OutBcOpcodeStep1 => Self(Op::OutBc, Phase::Opcode),
            // tablegen: OutBcPortStoreStep2
            Act::OutBcPortStoreStep2 => Self(Op::OutBc, Phase::PortStore),
            // tablegen: OutImmediateImmediateStep2
            Act::OutImmediateImmediateStep2 => Self(Op::OutImmediate, Phase::Immediate),
            // tablegen: OutImmediateOpcodeStep1
            Act::OutImmediateOpcodeStep1 => Self(Op::OutImmediate, Phase::Opcode),
            // tablegen: OutImmediatePortStoreStep3
            Act::OutImmediatePortStoreStep3 => Self(Op::OutImmediate, Phase::PortStore),
            // tablegen: PopOpcodeStep1
            Act::PopOpcodeStep1 => Self(Op::Pop, Phase::Opcode),
            // tablegen: PopStackHighStep3
            Act::PopStackHighStep3 => Self(Op::Pop, Phase::StackHigh),
            // tablegen: PopStackLowStep2
            Act::PopStackLowStep2 => Self(Op::Pop, Phase::StackLow),
            // tablegen: PrefixPrefixByteStep1
            Act::PrefixPrefixByteStep1 => Self(Op::Prefix, Phase::PrefixByte),
            // tablegen: PushOpcodeStep1
            Act::PushOpcodeStep1 => Self(Op::Push, Phase::Opcode),
            // tablegen: PushPushHighStep2
            Act::PushPushHighStep2 => Self(Op::Push, Phase::PushHigh),
            // tablegen: PushPushLowStep3
            Act::PushPushLowStep3 => Self(Op::Push, Phase::PushLow),
            // tablegen: ResDataStep2
            Act::ResDataStep2 => Self(Op::Cb(Cb::Res), Phase::Data),
            // tablegen: ResIndexedOpcodeStep1
            Act::ResIndexedOpcodeStep1 => Self(Op::Cb(Cb::Res), Phase::IndexedOpcode),
            // tablegen: ResOpcodeStep1
            Act::ResOpcodeStep1 => Self(Op::Cb(Cb::Res), Phase::Opcode),
            // tablegen: ResStoreStep3
            Act::ResStoreStep3 => Self(Op::Cb(Cb::Res), Phase::Store),
            // tablegen: ResetAssertStep1
            Act::ResetAssertStep1 => Self(Op::Reset, Phase::Assert),
            // tablegen: RetConditionalOpcodeStep1Select
            Act::RetConditionalOpcodeStep1Select => Self(Op::RetConditional, Phase::SelectReturn),
            // tablegen: RetConditionalStackHighStep3
            Act::RetConditionalStackHighStep3 => Self(Op::RetConditional, Phase::StackHigh),
            // tablegen: RetConditionalStackLowStep2
            Act::RetConditionalStackLowStep2 => Self(Op::RetConditional, Phase::StackLow),
            // tablegen: RetOpcodeStep1
            Act::RetOpcodeStep1 => Self(Op::Ret, Phase::Opcode),
            // tablegen: RetStackHighStep3
            Act::RetStackHighStep3 => Self(Op::Ret, Phase::StackHigh),
            // tablegen: RetStackLowStep2
            Act::RetStackLowStep2 => Self(Op::Ret, Phase::StackLow),
            // tablegen: ReturnInterruptOpcodeStep1
            Act::ReturnInterruptOpcodeStep1 => Self(Op::ReturnInterrupt, Phase::Opcode),
            // tablegen: ReturnInterruptStackHighStep3
            Act::ReturnInterruptStackHighStep3 => Self(Op::ReturnInterrupt, Phase::StackHigh),
            // tablegen: ReturnInterruptStackLowStep2
            Act::ReturnInterruptStackLowStep2 => Self(Op::ReturnInterrupt, Phase::StackLow),
            // tablegen: RlDataStep2
            Act::RlDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Rl)), Phase::Data),
            // tablegen: RlIndexedOpcodeStep1
            Act::RlIndexedOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rl)), Phase::IndexedOpcode),
            // tablegen: RlOpcodeStep1
            Act::RlOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rl)), Phase::Opcode),
            // tablegen: RlStoreStep3
            Act::RlStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Rl)), Phase::Store),
            // tablegen: RlaOpcodeStep1
            Act::RlaOpcodeStep1 => Self(Op::RotateA(Rotate::Rl), Phase::Opcode),
            // tablegen: RlcDataStep2
            Act::RlcDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Rlc)), Phase::Data),
            // tablegen: RlcIndexedOpcodeStep1
            Act::RlcIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Rlc)), Phase::IndexedOpcode)
            }
            // tablegen: RlcOpcodeStep1
            Act::RlcOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rlc)), Phase::Opcode),
            // tablegen: RlcStoreStep3
            Act::RlcStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Rlc)), Phase::Store),
            // tablegen: RlcaOpcodeStep1
            Act::RlcaOpcodeStep1 => Self(Op::RotateA(Rotate::Rlc), Phase::Opcode),
            // tablegen: RldDataStep2
            Act::RldDataStep2 => Self(Op::Rld, Phase::Data),
            // tablegen: RldOpcodeStep1
            Act::RldOpcodeStep1 => Self(Op::Rld, Phase::Opcode),
            // tablegen: RldRotateDigitsStep3
            Act::RldRotateDigitsStep3 => Self(Op::Rld, Phase::RotateDigits),
            // tablegen: RldStoreStep4
            Act::RldStoreStep4 => Self(Op::Rld, Phase::Store),
            // tablegen: RrDataStep2
            Act::RrDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Rr)), Phase::Data),
            // tablegen: RrIndexedOpcodeStep1
            Act::RrIndexedOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rr)), Phase::IndexedOpcode),
            // tablegen: RrOpcodeStep1
            Act::RrOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rr)), Phase::Opcode),
            // tablegen: RrStoreStep3
            Act::RrStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Rr)), Phase::Store),
            // tablegen: RraOpcodeStep1
            Act::RraOpcodeStep1 => Self(Op::RotateA(Rotate::Rr), Phase::Opcode),
            // tablegen: RrcDataStep2
            Act::RrcDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Rrc)), Phase::Data),
            // tablegen: RrcIndexedOpcodeStep1
            Act::RrcIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Rrc)), Phase::IndexedOpcode)
            }
            // tablegen: RrcOpcodeStep1
            Act::RrcOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Rrc)), Phase::Opcode),
            // tablegen: RrcStoreStep3
            Act::RrcStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Rrc)), Phase::Store),
            // tablegen: RrcaOpcodeStep1
            Act::RrcaOpcodeStep1 => Self(Op::RotateA(Rotate::Rrc), Phase::Opcode),
            // tablegen: RrdDataStep2
            Act::RrdDataStep2 => Self(Op::Rrd, Phase::Data),
            // tablegen: RrdOpcodeStep1
            Act::RrdOpcodeStep1 => Self(Op::Rrd, Phase::Opcode),
            // tablegen: RrdRotateDigitsStep3
            Act::RrdRotateDigitsStep3 => Self(Op::Rrd, Phase::RotateDigits),
            // tablegen: RrdStoreStep4
            Act::RrdStoreStep4 => Self(Op::Rrd, Phase::Store),
            // tablegen: RstOpcodeStep1
            Act::RstOpcodeStep1 => Self(Op::Rst, Phase::Opcode),
            // tablegen: RstPushHighStep2
            Act::RstPushHighStep2 => Self(Op::Rst, Phase::PushHigh),
            // tablegen: RstPushLowStep3
            Act::RstPushLowStep3 => Self(Op::Rst, Phase::PushLow),
            // tablegen: SbcByteDataStep2
            Act::SbcByteDataStep2 => Self(Op::Byte(ByteAlu::Sbc), Phase::Data),
            // tablegen: SbcByteDataStep4
            Act::SbcByteDataStep4 => Self(Op::Byte(ByteAlu::Sbc), Phase::Data),
            // tablegen: SbcByteDisplacementStep2
            Act::SbcByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Sbc), Phase::Displacement),
            // tablegen: SbcByteImmediateStep2
            Act::SbcByteImmediateStep2 => Self(Op::Byte(ByteAlu::Sbc), Phase::Immediate),
            // tablegen: SbcByteIndexAddressStep3
            Act::SbcByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Sbc), Phase::IndexAddress),
            // tablegen: SbcByteOpcodeStep1
            Act::SbcByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Sbc), Phase::Opcode),
            // tablegen: SbcWordAluHighStep3
            Act::SbcWordAluHighStep3 => Self(Op::Word(WordAlu::Sbc), Phase::AluHigh),
            // tablegen: SbcWordAluLowStep2
            Act::SbcWordAluLowStep2 => Self(Op::Word(WordAlu::Sbc), Phase::AluLow),
            // tablegen: SbcWordOpcodeStep1
            Act::SbcWordOpcodeStep1 => Self(Op::Word(WordAlu::Sbc), Phase::Opcode),
            // tablegen: ScfOpcodeStep1
            Act::ScfOpcodeStep1 => Self(Op::Scf, Phase::Opcode),
            // tablegen: SetDataStep2
            Act::SetDataStep2 => Self(Op::Cb(Cb::Set), Phase::Data),
            // tablegen: SetIndexedOpcodeStep1
            Act::SetIndexedOpcodeStep1 => Self(Op::Cb(Cb::Set), Phase::IndexedOpcode),
            // tablegen: SetOpcodeStep1
            Act::SetOpcodeStep1 => Self(Op::Cb(Cb::Set), Phase::Opcode),
            // tablegen: SetStoreStep3
            Act::SetStoreStep3 => Self(Op::Cb(Cb::Set), Phase::Store),
            // tablegen: SlaDataStep2
            Act::SlaDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Sla)), Phase::Data),
            // tablegen: SlaIndexedOpcodeStep1
            Act::SlaIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Sla)), Phase::IndexedOpcode)
            }
            // tablegen: SlaOpcodeStep1
            Act::SlaOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Sla)), Phase::Opcode),
            // tablegen: SlaStoreStep3
            Act::SlaStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Sla)), Phase::Store),
            // tablegen: SllDataStep2
            Act::SllDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Sll)), Phase::Data),
            // tablegen: SllIndexedOpcodeStep1
            Act::SllIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Sll)), Phase::IndexedOpcode)
            }
            // tablegen: SllOpcodeStep1
            Act::SllOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Sll)), Phase::Opcode),
            // tablegen: SllStoreStep3
            Act::SllStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Sll)), Phase::Store),
            // tablegen: SraDataStep2
            Act::SraDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Sra)), Phase::Data),
            // tablegen: SraIndexedOpcodeStep1
            Act::SraIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Sra)), Phase::IndexedOpcode)
            }
            // tablegen: SraOpcodeStep1
            Act::SraOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Sra)), Phase::Opcode),
            // tablegen: SraStoreStep3
            Act::SraStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Sra)), Phase::Store),
            // tablegen: SrlDataStep2
            Act::SrlDataStep2 => Self(Op::Cb(Cb::Rotate(Rotate::Srl)), Phase::Data),
            // tablegen: SrlIndexedOpcodeStep1
            Act::SrlIndexedOpcodeStep1 => {
                Self(Op::Cb(Cb::Rotate(Rotate::Srl)), Phase::IndexedOpcode)
            }
            // tablegen: SrlOpcodeStep1
            Act::SrlOpcodeStep1 => Self(Op::Cb(Cb::Rotate(Rotate::Srl)), Phase::Opcode),
            // tablegen: SrlStoreStep3
            Act::SrlStoreStep3 => Self(Op::Cb(Cb::Rotate(Rotate::Srl)), Phase::Store),
            // tablegen: SubByteDataStep2
            Act::SubByteDataStep2 => Self(Op::Byte(ByteAlu::Sub), Phase::Data),
            // tablegen: SubByteDataStep4
            Act::SubByteDataStep4 => Self(Op::Byte(ByteAlu::Sub), Phase::Data),
            // tablegen: SubByteDisplacementStep2
            Act::SubByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Sub), Phase::Displacement),
            // tablegen: SubByteImmediateStep2
            Act::SubByteImmediateStep2 => Self(Op::Byte(ByteAlu::Sub), Phase::Immediate),
            // tablegen: SubByteIndexAddressStep3
            Act::SubByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Sub), Phase::IndexAddress),
            // tablegen: SubByteOpcodeStep1
            Act::SubByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Sub), Phase::Opcode),
            // tablegen: XorByteDataStep2
            Act::XorByteDataStep2 => Self(Op::Byte(ByteAlu::Xor), Phase::Data),
            // tablegen: XorByteDataStep4
            Act::XorByteDataStep4 => Self(Op::Byte(ByteAlu::Xor), Phase::Data),
            // tablegen: XorByteDisplacementStep2
            Act::XorByteDisplacementStep2 => Self(Op::Byte(ByteAlu::Xor), Phase::Displacement),
            // tablegen: XorByteImmediateStep2
            Act::XorByteImmediateStep2 => Self(Op::Byte(ByteAlu::Xor), Phase::Immediate),
            // tablegen: XorByteIndexAddressStep3
            Act::XorByteIndexAddressStep3 => Self(Op::Byte(ByteAlu::Xor), Phase::IndexAddress),
            // tablegen: XorByteOpcodeStep1
            Act::XorByteOpcodeStep1 => Self(Op::Byte(ByteAlu::Xor), Phase::Opcode),
            // tablegen: end
        }
    }
}

impl Op {
    pub(crate) const fn is_djnz(self) -> bool {
        match self {
            Op::Djnz => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_block_transfer(self) -> bool {
        match self {
            Op::BlockTransfer => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_load_byte(self) -> bool {
        match self {
            Op::LoadByte => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_exchange_stack(self) -> bool {
        match self {
            Op::ExchangeStack => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_im1(self) -> bool {
        match self {
            Op::Im1 => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_push(self) -> bool {
        match self {
            Op::Push => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_in_immediate(self) -> bool {
        match self {
            Op::InImmediate => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_out_immediate(self) -> bool {
        match self {
            Op::OutImmediate => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_out_bc(self) -> bool {
        match self {
            Op::OutBc => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_rld(self) -> bool {
        match self {
            Op::Rld => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_index_cb(self) -> bool {
        match self {
            Op::IndexCb => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_dec_byte(self) -> bool {
        match self {
            Op::DecByte => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_pop(self) -> bool {
        match self {
            Op::Pop => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_return_interrupt(self) -> bool {
        match self {
            Op::ReturnInterrupt => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_in_bc(self) -> bool {
        match self {
            Op::InBc => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_im0_rst(self) -> bool {
        match self {
            Op::Im0Rst => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_nmi(self) -> bool {
        match self {
            Op::Nmi => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_inc_word(self) -> bool {
        match self {
            Op::IncWord => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_ccf(self) -> bool {
        match self {
            Op::Ccf => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_ei(self) -> bool {
        match self {
            Op::Ei => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }

    pub(crate) const fn is_scf_or_ccf(self) -> bool {
        match self {
            Op::Scf | Op::Ccf => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst => false,
        }
    }

    pub(crate) const fn is_block_input_or_block_output(self) -> bool {
        match self {
            Op::BlockInput | Op::BlockOutput => true,
            Op::Byte(_)
            | Op::Word(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => false,
        }
    }
}

// Conditional return resolves its path from flags at commit. The saved
// prepare outcome for that phase is the neutral Cond::Next.
impl Phase {
    pub(crate) const fn selects_at_commit(self) -> bool {
        match self {
            Phase::SelectReturn => true,
            Phase::AluHigh
            | Phase::AluLow
            | Phase::Assert
            | Phase::BlockDestination
            | Phase::BlockSource
            | Phase::Compare
            | Phase::Data
            | Phase::DataHigh
            | Phase::DataLow
            | Phase::Displacement
            | Phase::DummyOpcode
            | Phase::ExchangeWriteFirst
            | Phase::ExchangeWriteSecond
            | Phase::IgnoreVector
            | Phase::Immediate
            | Phase::ImmediateHigh
            | Phase::ImmediateLow
            | Phase::IndexAddress
            | Phase::IndexedOpcode
            | Phase::Opcode
            | Phase::PortData
            | Phase::PortStore
            | Phase::PrefixByte
            | Phase::PushHigh
            | Phase::PushLow
            | Phase::RelativeOffset
            | Phase::RelativeTarget
            | Phase::Rewind
            | Phase::RotateDigits
            | Phase::StackHigh
            | Phase::StackLow
            | Phase::Store
            | Phase::StoreHigh
            | Phase::StoreLow
            | Phase::VectorByte
            | Phase::VectorHigh
            | Phase::VectorLow
            | Phase::StackPointerLow
            | Phase::StackPointerHigh
            | Phase::SelectCall
            | Phase::SelectRelative
            | Phase::SelectCompare
            | Phase::SelectTransfer
            | Phase::SelectInput
            | Phase::SelectOutput => false,
        }
    }
}
