// SPDX-License-Identifier: MPL-2.0
//! Saved state that later steps need and that a cut must keep.
//!
//! The sequencer holds the additional format `$9` words and the
//! transition between master and interrupt frames. Those steps share
//! no latches with an executing instruction (ADR-0057 section 5).

use top_state::pod_struct;

/// No reset in progress.
pub const RESET_IDLE: u8 = 0;
/// C-16: reading the initial interrupt stack pointer from address 0.
pub const RESET_SSP: u8 = 1;
/// C-16: reading the initial program counter from address 4.
pub const RESET_PC: u8 = 2;

/// No exception in progress.
pub const EXCEPTION_IDLE: u8 = 0;
/// C-16: writing the stack frame.
pub const EXCEPTION_STACK: u8 = 1;
/// C-16 or C-18: reading the vector.
pub const EXCEPTION_VECTOR: u8 = 2;
/// C-18: interrupt acknowledge cycle.
pub const EXCEPTION_ACK: u8 = 3;
/// C-16: `RTE` is reading a frame.
pub const EXCEPTION_RTE: u8 = 4;

/// Continuation of reset, exceptions, interrupts, timing and `CAS2`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pending {
    /// C-18: synchronized interrupt level, 0 to 7. Zero means no request.
    pub ipl: u8,
    /// C-18: raw level on the most recent falling clock edge.
    pub ipl_previous: u8,
    /// C-18: an interrupt is pending until its acknowledge starts.
    pub interrupt_pending: bool,
    /// C-18: a trace exception is pending for the instruction boundary.
    pub trace_pending: bool,
    /// C-16: [`RESET_IDLE`], [`RESET_SSP`] or [`RESET_PC`].
    pub reset_step: u8,
    /// C-16 and C-18: [`EXCEPTION_IDLE`] and the steps that follow.
    pub exception_step: u8,
    /// C-16: vector number of the exception in progress.
    pub vector: u8,
    /// C-16: format code of the frame in progress.
    pub frame: u8,
    /// C-16: words still to stack, or the next RTE read.
    pub frame_left: u8,
    /// C-16: status register stacked or unstacked by the frame.
    pub saved_sr: u16,
    /// C-16: program counter stacked or unstacked by the frame.
    pub saved_pc: u32,
    /// C-16: opcode PC, including formats `$2` and `$9`.
    pub instruction_address: u32,
    /// C-18: highest pending interrupt level awaiting vector selection.
    /// The bus unit holds the bytes of a split vector read separately.
    pub vector_data: u32,
    /// C-21: overlap clocks still owed after a write. A Chip RAM write
    /// can be denied for many colour clocks, so the count is 32 bits.
    pub pending_clocks: u32,
    /// C-13: second operand address of `CAS2`.
    pub cas2_address: u32,
    /// C-13: compare value of `CAS`, or the first compare of `CAS2`.
    pub cas_compare: u32,
    /// C-13: second compare value of `CAS2`.
    pub cas2_compare: u32,
    /// Write data for `CAS` or the first update of `CAS2`. During EA
    /// resolution also holds a `MOVE` source or the low word of a long
    /// immediate preceding the EA.
    pub cas_update: u32,
    /// C-13: second update value of `CAS2`.
    pub cas2_update: u32,
}

pod_struct!(Pending {
    1 => ipl: u8 => 0..8,
    2 => ipl_previous: u8 => 0..8,
    3 => interrupt_pending: bool,
    4 => trace_pending: bool,
    5 => reset_step: u8 => 0..3,
    6 => exception_step: u8 => 0..5,
    7 => vector: u8,
    8 => frame: u8 => 0..16,
    9 => frame_left: u8 => 0..47,
    10 => saved_sr: u16,
    11 => saved_pc: u32,
    12 => instruction_address: u32,
    13 => vector_data: u32,
    14 => pending_clocks: u32,
    15 => cas2_address: u32,
    16 => cas_compare: u32,
    17 => cas2_compare: u32,
    18 => cas_update: u32,
    19 => cas2_update: u32,
});

impl Pending {
    /// Idle: no reset, interrupt, exception, remainder or `CAS2` operand.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            ipl: 0,
            ipl_previous: 0,
            interrupt_pending: false,
            trace_pending: false,
            reset_step: RESET_IDLE,
            exception_step: EXCEPTION_IDLE,
            vector: 0,
            frame: 0,
            frame_left: 0,
            saved_sr: 0,
            saved_pc: 0,
            instruction_address: 0,
            vector_data: 0,
            pending_clocks: 0,
            cas2_address: 0,
            cas_compare: 0,
            cas2_compare: 0,
            cas_update: 0,
            cas2_update: 0,
        }
    }
}
