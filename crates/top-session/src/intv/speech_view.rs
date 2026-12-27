// SPDX-License-Identifier: MPL-2.0
//! Intellivoice debugger — General Instrument SP0256-012 and SPB640.
//!
//! # Used in
//!
//! The optional speech module on the Intellivision cartridge bus.
//!
//! # Overview
//!
//! At a machine cut, show the serial microcode position, buffered data,
//! filter parameters and the last converter sample. The speech clock runs
//! independently at 3.12 MHz, with 312 clocks per sample (official \[1]).
//! Inspection never clocks either chip or reads ahead in the stream.
//!
//! # Register map
//!
//! ```text
//! CP1610 word   Read bit 15           Write
//! $0080         command pending       bits 7:0 load the command latch
//! $0081         FIFO full             bit 10 resets, else bits 9:0 enqueue
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Bit 15 reports a full command latch or FIFO (consensus \[2]).
//!    The command latch can be free while a phrase still plays. Standby
//!    also requires a halted sequencer (single-source, current model \[3]).
//! 2. The serial address is a byte address. In the FIFO window the address
//!    stays put and the next bit belongs to the oldest ten-bit word. Keep
//!    that word in the queue until its last bit leaves, even across a call
//!    to a ROM routine (single-source, current model \[2]\[4]).
//! 3. Only a live call has a return destination. The saved address latch
//!    itself survives a return (single-source, current model \[3]\[4]).
//!    The sixteen filter parameters appear in load order (official \[1]).
//!
//! # Known unknowns
//!
//! U-4306 covers fetch timing, FIFO edge cases and converter arithmetic.
//!
//! # References
//!
//! - \[1] General Instrument, *SP0256 design specification*, 0380-20,
//!   November 1981, tables 3–4. See `crates/top-sp0256/src/lib.rs:12-33`.
//! - \[2] Intellivoice port and stream specification,
//!   `crates/top-intv/src/voice.rs:7-41,175-203`.
//! - \[3] SP0256 command and call latches, `crates/top-sp0256/src/chip.rs:116-137,223-271`.
//! - \[4] Serial counters, `crates/top-sp0256/src/memory.rs:20-69`, and
//!   SPB640 queue, `crates/top-sp0256/src/fifo.rs:24-59,76-100`.

use top_core::intv::Board;
use top_host_api::{DebugError, IntvSpeechView};

pub(super) fn view(board: &Board) -> Result<IntvSpeechView, DebugError> {
    let voice = board.voice().ok_or(DebugError::Unavailable)?;
    let stream = voice.board();
    let position = stream.position();
    let chip = voice.speech();
    Ok(IntvSpeechView {
        ports: [board.peek(0x0080), board.peek(0x0081)],
        pending_command: chip.pending_command(),
        standby: chip.standby(),
        address: position.address,
        rom_bit: (!stream.reading_fifo()).then_some(position.bit),
        return_address: chip.in_subroutine().then_some(position.saved),
        fifo: stream.fifo().words().collect(),
        fifo_bit: stream.fifo().sent(),
        parameters: *chip.registers(),
        output: voice.level(),
    })
}
