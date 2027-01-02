// SPDX-License-Identifier: MPL-2.0
//! The scalars of the [common board](crate::board) outside its chips, for the
//! saved state of a machine.
//!
//! The chips have their own snapshots and check themselves. What they do
//! together is checked here. The memories and the devices of the endpoint stay
//! with the machine.

use top_psx_gpu::{Generation, Gpu, QUEUE_WORDS};
use top_state::{Pod, StateError};
use top_time::PsxTimebase;

use crate::{
    Beam, CommonBoard, ControllerPort, Device, Dma, Endpoint, InterruptController, MemoryControl,
    Timers, board::PART, dma, output::Sound, transfer::GpuTransfer,
};

/// Words of the longest uninterrupted part of a transfer.
const LONGEST_TRANSFER: u32 = 0x1_0000;
/// Clocks no stop reaches: the longest transfer on the slowest channel, and
/// room for a list header.
pub const LONGEST_STOP: u32 =
    dma::transfer_clocks(Device::Cdrom, LONGEST_TRANSFER, dma::CD_WORD_CLOCKS_USUAL) + 0x100;
/// Clocks no part of a step reaches: room for the slowest instruction.
pub const LONGEST_PART: u64 = 0x1_0000;
const _: () = assert!((PART as u64) < LONGEST_PART);
/// The longest processor window of a chopped burst.
pub const LONGEST_WINDOW: u32 = 128;

/// The board between two parts of a step.
#[derive(Clone, Copy, Pod)]
pub struct BoardState {
    /// System clocks since power on, at the end of a part of a step, at or
    /// after the cut.
    #[id(1)]
    pub clock: u64,
    /// DMA channels inside a chopped burst, and the clocks left of its
    /// processor window.
    #[id(2)]
    pub open: u8,
    #[id(3)]
    pub window: u32,
    #[id(4)]
    pub memory: MemoryControl,
    #[id(5)]
    pub interrupts: InterruptController,
    #[id(6)]
    pub timers: Timers,
    #[id(7)]
    pub dma: Dma,
    #[id(8)]
    pub beam: Beam,
    /// Clocks left of a transfer that stops the processor, and the window
    /// that opens after it.
    #[id(9)]
    pub stopped: u32,
    #[id(10)]
    pub next_window: u32,
    #[id(11)]
    pub gpu_transfer: Option<GpuTransfer>,
    #[id(12)]
    pub gpu_store: Option<u32>,
    #[id(13)]
    pub controller: ControllerPort,
    #[id(14)]
    pub sound: Sound,
}

impl BoardState {
    /// Name and version in a saved state, for a machine that keeps these
    /// scalars in one instance.
    pub const CHUNK: [u8; 4] = *b"PXCM";
    pub const VERSION: u16 = 1;

    /// Checks the scalars against each other and against the graphics chip of
    /// the same state. Returns the tick of the board.
    ///
    /// # Errors
    /// Rejects a state that no run reaches.
    pub fn check(&self, gpu: &Gpu, time: PsxTimebase) -> Result<u64, StateError> {
        let pending = (1..=PART).contains(&self.stopped);
        let gpu_valid = match (self.gpu_transfer, self.gpu_store) {
            (None, None) => true,
            (Some(transfer), None) => {
                pending && self.next_window == 0 && transfer.valid(self.dma.channel(Device::Gpu))
            }
            (None, Some(_)) => {
                pending
                    && gpu.wait().is_some_and(|wait| wait >= self.stopped)
                    && usize::from(gpu.queued()) == QUEUE_WORDS
                    && gpu.generation() == Generation::Later
            }
            (Some(_), Some(_)) => false,
        };
        let now = self
            .clock
            .checked_mul(time.system_clock())
            .ok_or(StateError::InvalidScalar)?;
        if gpu_valid
            && self.open >> dma::CHANNELS == 0
            && self.window <= LONGEST_WINDOW
            && self.stopped < LONGEST_STOP
            && self.next_window <= LONGEST_WINDOW
            // The window opens when the stop ends.
            && (self.stopped == 0 || self.window == 0)
            && self.beam.is_valid(now, time)
            && self.sound.is_valid(now, time)
        {
            Ok(now)
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl<E: Endpoint> CommonBoard<E> {
    /// The scalars between two parts of a step.
    #[must_use]
    pub const fn state(&self) -> BoardState {
        BoardState {
            clock: self.clock,
            open: self.open,
            window: self.window,
            memory: self.memory,
            interrupts: self.interrupts,
            timers: self.timers,
            dma: self.dma,
            beam: self.beam,
            stopped: self.stopped,
            next_window: self.next_window,
            gpu_transfer: self.gpu_transfer,
            gpu_store: self.gpu_store,
            controller: self.controller,
            sound: self.sound,
        }
    }

    /// Puts checked scalars back. The chips and the endpoint are not part of
    /// them.
    pub const fn set_state(&mut self, state: &BoardState) {
        self.set_memory(state.memory);
        self.clock = state.clock;
        self.open = state.open;
        self.window = state.window;
        self.interrupts = state.interrupts;
        self.timers = state.timers;
        self.dma = state.dma;
        self.beam = state.beam;
        self.stopped = state.stopped;
        self.next_window = state.next_window;
        self.gpu_transfer = state.gpu_transfer;
        self.gpu_store = state.gpu_store;
        self.controller = state.controller;
        self.sound = state.sound;
    }
}

#[test]
fn board_layout_is_locked() {
    use top_state::file::{assert_locked_layout, layout};
    assert_locked_layout(
        BoardState::CHUNK,
        BoardState::VERSION,
        layout::<BoardState>(),
    );
}
