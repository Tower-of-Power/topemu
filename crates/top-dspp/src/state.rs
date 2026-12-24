// SPDX-License-Identifier: MPL-2.0
//! Canonical continuation scalars for the standalone DSPP.

use top_state::{Pod, StateError};

use crate::fifo::{DAC_CHANNELS, EI_CHANNELS, EO_CHANNELS, InputFifo, OutputFifo};

pub(crate) const ADDRESS_MASK: u16 = 0x3ff;
pub(crate) const NO_ADDRESS: u16 = ADDRESS_MASK + 1;
pub(crate) const DEFAULT_RELOAD: u16 = 565;
pub(crate) const FRAME_TAIL: u32 = 3;
pub(crate) const N_WORDS: usize = 512;
pub(crate) const I_WORDS: usize = 256;
pub(crate) const EI_WORDS: usize = 128;
pub(crate) const QUICK_WORDS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Destination {
    #[id(1)]
    pub(crate) address: u16,
    #[id(2)]
    pub(crate) indirect: bool,
}

impl Destination {
    pub(crate) const NONE: Self = Self {
        address: NO_ADDRESS,
        indirect: false,
    };

    pub(crate) const fn valid(self) -> bool {
        self.address <= ADDRESS_MASK || (self.address == NO_ADDRESS && !self.indirect)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(crate) enum LoadPhase {
    Idle = 0,
    Operands = 1,
    Ready = 2,
    MoveAddress = 3,
    MoveWrite = 4,
    BranchWait = 5,
    MoveWait = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct OperandLoader {
    #[id(1)]
    pub(crate) phase: LoadPhase,
    #[id(2)]
    pub(crate) instruction: u16,
    #[id(3)]
    pub(crate) left: u8,
    #[id(4)]
    pub(crate) requests: u8,
    #[id(5)]
    pub(crate) packed: u16,
    #[id(6)]
    pub(crate) packed_left: u8,
    #[id(7)]
    pub(crate) pointer: Destination,
    #[id(8)]
    pub(crate) pointer_writeback: bool,
    #[id(9)]
    pub(crate) destination: Destination,
    #[id(10)]
    pub(crate) move_value: u16,
}

impl OperandLoader {
    pub(crate) const fn power_on() -> Self {
        Self {
            phase: LoadPhase::Idle,
            instruction: 0,
            left: 0,
            requests: 0,
            packed: 0,
            packed_left: 0,
            pointer: Destination::NONE,
            pointer_writeback: false,
            destination: Destination::NONE,
            move_value: 0,
        }
    }

    fn valid(&self) -> bool {
        self.left <= 5
            && self.requests < 32
            && self.packed_left <= 2
            && self.pointer.valid()
            && self.destination.valid()
            && (self.pointer.address == NO_ADDRESS || self.pointer.indirect)
            && (!self.pointer_writeback || self.pointer.indirect)
            && self.valid_phase()
    }

    fn valid_phase(&self) -> bool {
        if self.phase != LoadPhase::Operands
            && (self.left != 0 || self.packed_left != 0 || self.pointer != Destination::NONE)
        {
            return false;
        }
        let move_instruction = matches!(self.instruction >> 10, 0x24 | 0x26 | 0x27);
        let move_destination =
            move_instruction && self.requests == 0 && self.destination.address != NO_ADDRESS;
        match self.phase {
            LoadPhase::Idle => *self == Self::power_on(),
            LoadPhase::Operands => {
                self.left != 0
                    && (self.instruction & 0x8000 == 0 || (move_destination && self.left == 1))
            }
            LoadPhase::Ready => self.instruction & 0x8000 == 0,
            LoadPhase::MoveAddress => move_destination && self.destination.indirect,
            LoadPhase::MoveWrite => move_destination,
            LoadPhase::BranchWait => {
                self.instruction >= 0xa000 || self.instruction & 0xff80 == 0x8080
            }
            LoadPhase::MoveWait => move_instruction && self.destination == Destination::NONE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Cruncher {
    #[id(1)]
    pub(crate) left: u8,
    #[id(2)]
    pub(crate) result: i32,
    #[id(3)]
    pub(crate) flags: u8,
    #[id(4)]
    pub(crate) destination: Destination,
}

impl Cruncher {
    pub(crate) const fn power_on() -> Self {
        Self {
            left: 0,
            result: 0,
            flags: 0,
            destination: Destination::NONE,
        }
    }

    fn valid(self) -> bool {
        self.left <= 3
            && valid_acc(self.result)
            && self.flags < 32
            && self.destination.valid()
            && (self.left != 0 || self == Self::power_on())
    }
}

fn valid_acc(acc: i32) -> bool {
    (-0x8_0000..=0x7_ffff).contains(&acc)
}

/// DSPP fetch, operand-loader and cruncher registers at a tick boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PipelineState {
    #[id(1)]
    pub(crate) pc: u16,
    #[id(2)]
    pub(crate) nr: u16,
    #[id(3)]
    pub(crate) subr: u16,
    #[id(4)]
    pub(crate) rbase: u8,
    #[id(5)]
    pub(crate) rmap: u8,
    #[id(6)]
    pub(crate) op_mask: u8,
    #[id(7)]
    pub(crate) delay: u16,
    #[id(8)]
    pub(crate) sleeping: bool,
    #[id(9)]
    pub(crate) operands: [u16; 5],
    #[id(10)]
    pub(crate) loader: OperandLoader,
    #[id(11)]
    pub(crate) cruncher: Cruncher,
    #[id(12)]
    pub(crate) writeback: Destination,
    #[id(13)]
    pub(crate) writeback_value: u16,
    #[id(14)]
    pub(crate) acc: i32,
    #[id(15)]
    pub(crate) flags: u8,
}

impl PipelineState {
    pub(crate) const fn power_on() -> Self {
        Self {
            pc: 0,
            nr: 0,
            subr: 0,
            rbase: 0,
            rmap: 0,
            op_mask: 0,
            delay: NO_ADDRESS,
            sleeping: false,
            operands: [0; 5],
            loader: OperandLoader::power_on(),
            cruncher: Cruncher::power_on(),
            writeback: Destination::NONE,
            writeback_value: 0,
            acc: 0,
            flags: 0,
        }
    }

    fn valid(&self) -> bool {
        self.pc <= ADDRESS_MASK
            && self.subr <= ADDRESS_MASK
            && self.delay <= NO_ADDRESS
            && self.rbase < 64
            && self.rmap < 8
            && self.op_mask < 32
            && self.loader.valid()
            && self.cruncher.valid()
            && self.writeback.valid()
            && valid_acc(self.acc)
            && self.flags < 32
            && (!self.sleeping
                || (self.loader.phase == LoadPhase::Idle && self.delay == NO_ADDRESS))
            && (self.delay == NO_ADDRESS || self.loader.phase == LoadPhase::Idle)
            && (self.loader.phase != LoadPhase::BranchWait || self.cruncher.left != 0)
            && (self.loader.phase != LoadPhase::MoveWait || self.writes_full())
    }

    pub(crate) const fn writes_full(&self) -> bool {
        self.writeback.address != NO_ADDRESS && self.cruncher.destination.address != NO_ADDRESS
    }

    /// The next sequential or post-slot instruction/operand address.
    #[must_use]
    pub const fn pc(&self) -> u16 {
        self.pc
    }

    /// The most recently fetched N-memory word.
    #[must_use]
    pub const fn nr(&self) -> u16 {
        self.nr
    }

    /// The saved subroutine return address.
    #[must_use]
    pub const fn subr(&self) -> u16 {
        self.subr
    }

    /// The current branch delay slot's N-memory address, if a slot is pending.
    #[must_use]
    pub const fn branch_slot(&self) -> Option<u16> {
        if self.delay == NO_ADDRESS {
            None
        } else {
            Some(self.delay)
        }
    }

    /// The signed 20-bit accumulator, including the guard bits.
    #[must_use]
    pub const fn accumulator(&self) -> i32 {
        self.acc
    }

    /// Latched `N`, `V`, `C`, `Z`, and `X`, from bit 4 to bit 0.
    #[must_use]
    pub const fn flags(&self) -> u8 {
        self.flags
    }

    /// The `RBASE` and `RMAP` register pair.
    #[must_use]
    pub const fn register_mapping(&self) -> (u8, u8) {
        (self.rbase, self.rmap)
    }

    /// The `OP_MASK` operand reuse bits.
    #[must_use]
    pub const fn operand_mask(&self) -> u8 {
        self.op_mask
    }

    /// Whether instruction fetch has stopped at `SLEEP`.
    #[must_use]
    pub const fn sleeping(&self) -> bool {
        self.sleeping
    }

    /// The number of operands still to be resolved for the current instruction.
    #[must_use]
    pub const fn operands_remaining(&self) -> u8 {
        self.loader.left
    }

    /// The cruncher's remaining propagation ticks.
    #[must_use]
    pub const fn compute_ticks_remaining(&self) -> u8 {
        self.cruncher.left
    }

    /// Whether nothing is loading, computing or waiting to write.
    pub(crate) fn at_rest(&self) -> bool {
        self.loader.phase == LoadPhase::Idle
            && self.cruncher.left == 0
            && self.writeback.address == NO_ADDRESS
    }

    /// Whether a completed arithmetic operation or move is waiting to write.
    #[must_use]
    pub fn writeback_pending(&self) -> bool {
        self.writeback.address != NO_ADDRESS || self.loader.phase == LoadPhase::MoveWrite
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct DacLatch {
    #[id(1)]
    pub(crate) queued: [i16; 2],
    #[id(2)]
    pub(crate) count: u8,
    #[id(3)]
    pub(crate) held: i16,
}

impl DacLatch {
    const fn power_on() -> Self {
        Self {
            queued: [0; 2],
            count: 0,
            held: 0,
        }
    }
}

/// Standalone DSPP snapshot, including local memories and in-flight work.
/// Board clock alignment and DMA grants are owned by the composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct DsppState {
    #[id(1)]
    pub(crate) pipeline: PipelineState,
    #[id(2)]
    pub(crate) n: [u16; N_WORDS],
    #[id(3)]
    pub(crate) i: [u16; I_WORDS],
    #[id(4)]
    pub(crate) ei: [u16; EI_WORDS],
    #[id(5)]
    pub(crate) quick: [u16; QUICK_WORDS],
    #[id(6)]
    pub(crate) ei_fifo: [InputFifo; EI_CHANNELS],
    #[id(7)]
    pub(crate) eo_fifo: [OutputFifo; EO_CHANNELS],
    #[id(8)]
    pub(crate) dac: [DacLatch; DAC_CHANNELS],
    #[id(9)]
    pub(crate) remaining: u32,
    #[id(10)]
    pub(crate) reload: u16,
    #[id(11)]
    pub(crate) audlock: bool,
    #[id(12)]
    pub(crate) running: bool,
    #[id(13)]
    pub(crate) noise: u16,
    #[id(14)]
    pub(crate) sema_data: u16,
    #[id(15)]
    pub(crate) sema_flags: u8,
    #[id(16)]
    pub(crate) interrupt_word: u16,
}

impl DsppState {
    /// Initializes a cold DSPP with its run gate closed.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            pipeline: PipelineState::power_on(),
            n: [0; N_WORDS],
            i: [0; I_WORDS],
            ei: [0; EI_WORDS],
            quick: [0; QUICK_WORDS],
            ei_fifo: [InputFifo::power_on(); EI_CHANNELS],
            eo_fifo: [OutputFifo::power_on(); EO_CHANNELS],
            dac: [DacLatch::power_on(); DAC_CHANNELS],
            remaining: DEFAULT_RELOAD as u32 + FRAME_TAIL,
            reload: DEFAULT_RELOAD,
            audlock: false,
            running: false,
            noise: 1,
            sema_data: 0,
            sema_flags: 0,
            interrupt_word: 0,
        }
    }

    /// Checks pipeline, DMA FIFO, DAC and timing continuations.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if any saved field is out of bounds or the
    /// pipeline representation is inconsistent.
    pub fn validate(&self) -> Result<(), StateError> {
        if !self.pipeline.valid()
            || self.remaining > u32::from(u16::MAX) + FRAME_TAIL
            || self.noise == 0
            || self.sema_flags >= 16
            || self.dac.iter().any(|channel| channel.count > 2)
            || self.ei_fifo.iter().any(|fifo| !fifo.valid())
            || self.eo_fifo.iter().any(|fifo| !fifo.valid())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
