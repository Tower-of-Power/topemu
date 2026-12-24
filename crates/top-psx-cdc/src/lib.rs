// SPDX-License-Identifier: MPL-2.0
//! Host interface of the CD-ROM controller of the first `PlayStation`:
//! the four register addresses, their banks, the parameter and result
//! queues and the interrupt flags.
//!
//! # Used in
//!
//! - The first Sony `PlayStation`, every console model.
//!
//! # Overview
//!
//! The CD-ROM subsystem is a decoder chip and a small sub-CPU that runs
//! the drive. The main CPU sees four byte-wide addresses. The low two
//! bits of the first address select one of four register banks for the
//! other three. Software writes parameter bytes, then a command number,
//! and waits for an interrupt; the response bytes are then read from the
//! result queue. Sector data is read through a separate data register or
//! by DMA \[1].
//!
//! This crate is the register side only: the banks, the status byte,
//! both queues, the interrupt flags and mask, the request register and
//! the four volume registers. It hands a written command to its owner
//! ([`Cdc::take_command`]) and accepts a response ([`Cdc::respond`]). The
//! command behaviour, the drive, the sector buffer and all timing are
//! later tickets.
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1]. Every statement below carries that label unless it
//! says `open` or `choice`. No emulator source was consulted.
//!
//! # Register / port map
//!
//! Addresses `0x1f80_1800` to `0x1f80_1803`. "Bank" is the value of bits
//! 1..0 of the first address.
//!
//! | Address | Read, banks 0 and 2 | Read, banks 1 and 3 |
//! |---|---|---|
//! | +0 | HSTS, status | HSTS |
//! | +1 | RESULT, result queue | RESULT |
//! | +2 | RDDATA, sector data | RDDATA |
//! | +3 | HINTMSK, interrupt mask | HINTSTS, interrupt flags |
//!
//! | Address | Write, bank 0 | Write, bank 1 | Write, bank 2 | Write, bank 3 |
//! |---|---|---|---|---|
//! | +0 | ADDRESS, bank | ADDRESS | ADDRESS | ADDRESS |
//! | +1 | COMMAND | WRDATA | CI | ATV2, right to right |
//! | +2 | PARAMETER | HINTMSK | ATV0, left to left | ATV3, right to left |
//! | +3 | HCHPCTL, request | HCLRCTL, clear | ATV1, left to right | ADPCTL |
//!
//! Status (`doc (psx-spx)`):
//!
//! | Bits | Name | Meaning |
//! |---|---|---|
//! | 1..0 | RA | Register bank, readable and writable |
//! | 2 | ADPBUSY | Compressed audio is playing |
//! | 3 | PRMEMPT | Parameter queue empty |
//! | 4 | PRMWRDY | Parameter queue not full |
//! | 5 | RSLRRDY | Result queue not empty |
//! | 6 | DRQSTS | Sector data transfer pending |
//! | 7 | BUSYSTS | The sub-CPU is taking a command |
//!
//! Request, HCHPCTL (`doc (psx-spx)`): bit 5 SMEN, bit 6 BFWR, bit 7
//! BFRD; bits 4..0 are written as zero.
//!
//! Interrupt flags, mask and clear: bits 2..0 hold the
//! response type, bit 3 BFEMPT, bit 4 BFWRDY. The upper three bits of the
//! flags read as ones. In the clear register a one clears the matching
//! flag; bit 5 is SMADPCLR, bit 6 CLRPRM empties the parameter queue and
//! bit 7 is CHPRST.
//!
//! ADPCTL: bit 0 mutes compressed audio, bit 5 applies
//! the four volume registers.
//!
//! # Behaviour and quirks
//!
//! 1. **Parameter queue.** 16 bytes. When it is full PRMWRDY clears. The
//!    longest command takes 13 parameter bytes. A further write is dropped
//!    (`choice`).
//! 2. **Response types.** 1 data ready, 2 complete, 3 acknowledge, 4 data
//!    end, 5 error. The three bits are one number, not three flags; BFEMPT
//!    and BFWRDY combine with it. Most commands answer with type 3 and a
//!    status byte; some then answer again with type 2. Responses are
//!    delivered one at a time: the next waits until the program clears the
//!    current one.
//! 3. **Result queue.** 16 bytes. RSLRRDY clears after the last response
//!    byte is read. Further reads return zero up to the sixteenth byte and
//!    then start again at the first one. Clearing the response type drains
//!    the queue (U-4543).
//! 4. **Volumes.** Writes to ATV0..ATV3 take effect only when ADPCTL bit
//!    5 is written. `0x80` is the normal level.
//! 5. **Early commands.** The controller takes a command only while no
//!    response is pending. A command written earlier stays in the register,
//!    BUSYSTS stays set, and a later write replaces it (U-4544).
//! 6. **Error codes** in the second byte of a type 5 response. With status
//!    bit 0: `0x10` bad sub-function or parameter, `0x20` wrong parameter
//!    count, `0x40` unknown command, `0x80` not ready. With status bit 2:
//!    `0x04` seek failed, `0x08` lid opened. The last one arrives without a
//!    command.
//! 7. **Not modelled.** SMADPCLR, CHPRST and the sound map registers WRDATA
//!    and CI. Software can see a flag change half way when it polls the
//!    flags on older boards; the flags change at once here.
//!
//! # Known unknowns
//!
//! - U-4543: what the result queue returns after an acknowledge drained it.
//! - U-4544: a command written while the controller is busy.
//! - Not written and not yet filed: seek and spin-up times (U-4540 and
//!   U-4542 in the research notes), sub-CPU versions (U-4541).
//!
//! # References
//!
//! 1. psx-spx, "CDROM Drive",
//!    <https://psx-spx.consoledev.net/cdromdrive/>. Community hardware
//!    specification, read in full for this crate. Confidence: high.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "register fields are explicit fixed-width bit patterns"
)]
#![allow(
    clippy::doc_markdown,
    reason = "command and signal names in prose keep the spelling of the hardware documentation"
)]

mod cdc;
mod command;

pub use cdc::{Cdc, Request, Snapshot};
pub use command::{Command, Interrupt};

/// Bus address of the first of the four registers.
pub const BASE_ADDRESS: u32 = 0x1f80_1800;
/// Bytes the parameter queue holds.
pub const PARAMETER_SIZE: usize = 16;
/// Bytes the result queue holds in this model.
pub const RESULT_SIZE: usize = 16;
/// Revision of the behaviour this crate implements. A stored state with
/// another revision is refused.
pub const BEHAVIOUR_REV: u16 = 1;

/// Bits of the status byte most responses start with.
pub mod stat {
    /// A command failed.
    pub const ERROR: u8 = 1;
    /// The spindle motor is on.
    pub const MOTOR_ON: u8 = 1 << 1;
    /// A seek failed.
    pub const SEEK_ERROR: u8 = 1 << 2;
    /// The disc identity check failed.
    pub const ID_ERROR: u8 = 1 << 3;
    /// The lid is or was open.
    pub const SHELL_OPEN: u8 = 1 << 4;
    /// Reading data sectors.
    pub const READ: u8 = 1 << 5;
    /// Seeking.
    pub const SEEK: u8 = 1 << 6;
    /// Playing audio.
    pub const PLAY: u8 = 1 << 7;
}

/// Bits of the mode byte the Setmode command writes.
pub mod mode {
    /// Audio tracks may be played.
    pub const CDDA: u8 = 1;
    /// Pause at the end of an audio track.
    pub const AUTO_PAUSE: u8 = 1 << 1;
    /// Send position reports while playing audio.
    pub const REPORT: u8 = 1 << 2;
    /// Deliver only the compressed audio sectors the filter selects.
    pub const XA_FILTER: u8 = 1 << 3;
    /// Documented as the "ignore" bit.
    pub const IGNORE: u8 = 1 << 4;
    /// Deliver whole sectors (`0x924` bytes) instead of user data (`0x800`).
    pub const WHOLE_SECTOR: u8 = 1 << 5;
    /// Send compressed audio sectors to the sound unit.
    pub const XA_ADPCM: u8 = 1 << 6;
    /// Double speed.
    pub const DOUBLE_SPEED: u8 = 1 << 7;
}

/// Second byte of an error response.
pub mod error {
    /// Bad sub-function or parameter value.
    pub const BAD_PARAMETER: u8 = 0x10;
    /// Wrong number of parameter bytes.
    pub const WRONG_COUNT: u8 = 0x20;
    /// Unknown command number.
    pub const BAD_COMMAND: u8 = 0x40;
    /// The controller cannot answer yet.
    pub const NOT_READY: u8 = 0x80;
    /// The seek failed; sent as a second response.
    pub const SEEK_FAILED: u8 = 0x04;
    /// The lid was opened; sent without a command.
    pub const LID_OPENED: u8 = 0x08;
}
