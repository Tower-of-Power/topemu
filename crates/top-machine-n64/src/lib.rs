// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 machine: the assembly of ADR-0059.
//!
//! # Overview
//!
//! This crate wires the processor to the board of `top_n64`, plugs in the
//! cartridge, the controllers and their paks, and runs every unit in the order
//! of its clock. The chips carry their own specifications; the notes below
//! cover what only the assembly decides.
//!
//! # Register / port map
//!
//! See `top_n64::map`.
//!
//! # Behaviour and quirks
//!
//! 1. **Order.** Each unit has the tick of its next part. The earliest part
//!    runs, and on a tie the order is that of ADR-0059 §4, the processor last.
//!    A run stops before the first part at or after its target, so nothing has
//!    happened at or after a cut. The two processors reach another unit only
//!    through a register or a request, so between two of those the machine
//!    compares nothing but their own two ticks with the first tick of the rest.
//! 2. **Parts.** The processor makes at most one request in a part. The signal
//!    processor runs an instruction, or a pair. The display processor reads a
//!    command, loads a texture, or draws one line. The peripheral interface
//!    moves up to 128 bytes, at the end of their time. A transfer of the signal
//!    processor and one of the serial interface move at once, at the end of
//!    their time. The video interface reads a line when the line starts.
//! 3. **Signal processor transfers** move 3.7 bytes in a processor clock
//!    (`doc-verified` \[1]). The fixed cost that the page mentions has no value
//!    there and is not counted.
//! 4. **Serial interface.** The time is that of the link and of the frame on
//!    the joybus, see `top_n64::si` and `top_joybus`. The devices see the
//!    controls as they are when the frame ends (`choice`).
//! 5. **Stopped processor.** A request without an answer, a failure that the
//!    PIF reports, or an instruction that the processor model does not have
//!    stops the processor. Everything else goes on, so fields still end and a
//!    run returns. [`Machine::stop`] tells why.
//! 6. **Reset button.** Pressing it warns the program. The processor starts
//!    again half a second later, when the button is up. Nothing else is reset
//!    (`doc-verified` in `top_n64::pif`). With a boot ROM the processor starts
//!    in it; after a direct boot it enters the cartridge's boot code through
//!    `top_n64::boot::warm_enter` with register 21 (`s5`) set to `1`.
//! 7. **Display processor status.** The command and transfer bits are set from
//!    the first command until none is left, and the pipeline bits until a full
//!    synchronisation ends (`doc-verified` \[2]). The bit for a ready command
//!    buffer, which \[2] does not explain, stays clear.
//! 8. **Picture.** Every line of a field comes out with all its dots. Lines
//!    outside the active area are black. While the interface is off there is no
//!    signal: the lines are blank, with the length and the number of the video
//!    standard, so that fields still end (`choice`).
//! 9. **Fields.** A field starts with the first line that the interface counts.
//!    With interlaced output field 0 is the upper one and field 1 the lower
//!    one (U-5162).
//! 10. **Sound.** The converter holds a sample until the next one. Each frame of
//!     the 48 kHz grid is the average of what it held during that frame. Frame n
//!     covers the time from tick n of that grid to tick n + 1. When the
//!     interface has nothing to play the output is zero (`choice`).
//! 11. **Power on.** Main memory and its ninth bits hold the fill of the kernel.
//!     Everything else starts at zero or at its reset value.
//! 12. **Media.** The bytes of the cartridge's save memory and of each
//!     Controller Pak go in and out as plain bytes. The machine knows no file.
//! 13. **Idle loop.** A program that waits for an interrupt in a branch to
//!     itself changes only two registers of the processor, `Random` and
//!     `Count`. The machine leaves those turns out up to the next part that can
//!     end the wait, and sets the two registers to what the turns would have
//!     left. This is no `choice`: the state is the same at every cut.
//!
//! # What is not written yet
//!
//! - The 64DD.
//! - Speed: the parts that are not left out run one by one.
//!
//! # Known unknowns
//!
//! - U-5103: time of main memory. U-5122: the signal processor's pipeline.
//! - U-5135: time of the display processor. U-5166: time of the PIF.
//! - U-5162: lines of the two fields.
//!
//! # References
//!
//! 1. N64brew wiki, *Reality Signal Processor/Interface*,
//!    <https://n64brew.dev/wiki/Reality_Signal_Processor/Interface>. Read
//!    2026-12-24.
//! 2. N64brew wiki, *Reality Display Processor/Interface*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor/Interface>. Read
//!    2026-12-24.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod debug;
mod machine;
mod output;
mod plugs;
mod run;
mod schedule;
mod state;
#[cfg(test)]
mod testing;

pub use debug::rcp_registers;
pub use machine::{Boot, Launch, LaunchError, Machine, Stopped};
pub use plugs::{CONNECTOR, Pak};
pub use run::{FastPaths, HostError, N64, N64Ext};
pub use state::{OTHER_TRANSFER, Parameters, Scalars};
pub use top_joybus::{
    CLOCK_BLOCK_BYTES, CLOCK_BLOCKS, CONTROLLER_PAK_BYTES, CartridgeSlot, Clock, Controller,
    ControllerPak, MAX_CONTROLLER_PAK_BANKS, MAX_CONTROLLER_PAK_BYTES, POWER_OFF, POWER_ON,
    TransferPak, button, transfer_status,
};
pub use top_n64::boot::Refusal;
pub use top_n64::cartridge::SaveKind;
pub use top_n64::clock::Standard;
pub use top_n64::flash::Model as FlashModel;
pub use top_n64::map::Request;
pub use top_n64::pif::{Cic, Failure as PifFailure};
pub use top_n64::save_table;
pub use top_time::civil::CivilTime;

/// Machine tag in saved states (ADR-0059 §3).
pub const MACHINE_TAG: [u8; 4] = *b"N64C";
/// Epoch 2 counts processor cache transfers and their effect on the CP0 timer.
pub const BEHAVIOUR_EPOCH: u16 = 2;
/// Revision of the order in crate note 1 (ADR-0059 §4).
pub const TIE_REVISION: u16 = 1;
