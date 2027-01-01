// SPDX-License-Identifier: MPL-2.0
//! PlayStation machine: the assembly of ADR-0053.
//!
//! # Overview
//!
//! This crate wires the processor, the geometry engine and the motion
//! decoder to the graphics chip, the sound chip, the CD controller and the
//! board units, and steps them on one clock. The order inside a step is
//! ADR-0053 §4. The chips carry their own specifications; the notes below
//! cover what only the assembly decides.
//!
//! The machine counts system clocks from power on. A tick of
//! [`top_time::PsxTimebase`] is a fraction of one, fine enough that every
//! video clock is a whole number of ticks.
//!
//! # Register / port map
//!
//! See `top_psx::map` for the regions. [`board`] routes each access.
//!
//! # Behaviour and quirks
//!
//! 1. **Position of an access.** Devices run up to the clocks charged so far
//!    in the instruction, then the access takes effect. RAM, the scratchpad
//!    and the firmware hold nothing a device changes inside an instruction,
//!    so an access to them does not run the devices.
//! 2. **Waits** (`single-source (Mednafen)` \[1], U-4501). A load from RAM
//!    takes five clocks more, one from a device inside the processor package
//!    three, and one from the scratchpad none. The first word an instruction
//!    fetches from RAM takes four and each further word of a cache refill
//!    one. Regions outside the package use the delay registers. A store
//!    takes none: the write queue is not modelled.
//! 3. **Narrow accesses.** A device register is 32 bits wide, or 16 in the
//!    sound chip and 8 in the CD controller. A narrow store shifts the whole
//!    register of the processor to its byte lane (`single-source (Mednafen)`
//!    \[2]). An access wider than the CD controller's bus repeats one address,
//!    or steps through them if its delay register says so.
//! 4. **Line** (`single-source (Mednafen)` \[3]). The last 200 video clocks
//!    of a line are the horizontal blank that the timers see. The next line
//!    begins when it ends. The dot counter restarts with each line and counts
//!    whole dots.
//! 5. **Vertical blank** (`single-source (Mednafen)` \[3], `doc (psx-spx)` \[5]).
//!    It begins at the line the display range ends at (`Y2`) and ends at the
//!    line the range starts at (`Y1`). Both are tested at the start of a line
//!    only. Outside the display range, `GPUSTAT.31` holds `Y & 1`; inside it,
//!    `GPUSTAT.31` holds the LSB of the VRAM row being scanned out
//!    (`(Y + row) & 1` in 240-line mode, `(Y + short_frame) & 1` in 480i),
//!    which also selects the rows skipped when `GP0(E1h).10 = 0`.
//! 6. **Lines per field** (`doc (psx-spx)` \[5]). 263 or 314; interlaced, 263
//!    and 262 or 313 and 312 in turn. The mode is read at line zero. The field
//!    flag (`1` = long 263/313-line frame, `0` = short 262/312-line frame) is
//!    retained while interlace is off, reset to long by `GP1(00h)`, and
//!    toggles on the last scanline of each interlaced frame (before line zero)
//!    in `GPUSTAT.13` on GPU-2 (always `0` on GPU-0).
//! 7. **Edges between two system clocks** take effect at the later one
//!    (`choice`).
//! 8. **DMA.** One uninterrupted part is served after each instruction: a
//!    burst, a window of a chopped burst, a block, or a list node. While the
//!    processor window of a chopped burst is open no channel runs
//!    (`choice`).
//! 9. **Drawing.** Each GP0 word of a DMA write arrives after its bus
//!    clocks, including the header for the first word of a list node.
//!    Within the node the FIFO takes words while the chip draws. Between
//!    nodes the CPU runs and selection waits for a new request. Thus a list
//!    can finish before its last draw, but a mode 2 transfer cannot fetch
//!    the next header during that draw (GPU notes 9, 26–28, DMA note 9).
//!    On the later chip a CPU or DMA write refused by a full queue waits
//!    for drawing to make room. Without a running command (a readback
//!    blocking the queue) the word is lost (`choice`, U-4521).
//! 10. **Unused addresses** of the I/O page read zero and ignore stores
//!     (`single-source (Mednafen)` \[2], U-4582).
//! 11. **CD controller version.** Each main board gets one of the versions
//!     that \[4] lists for it, with the region text of the console. The
//!     document names none for the early PU-8 board, which gets that of the
//!     PU-7 (`choice`). Where it lists several, the choice between them is
//!     ours too (U-4541).
//!
//! 12. **Saved state.** The machine gives control back between instructions,
//!     and every 512 clocks while a transfer stops the processor. A cut of the
//!     kernel can fall anywhere: the state then holds the end of the part that
//!     crosses it, and the next run starts there. No cut can separate two
//!     devices inside a round, because the round has no point where the
//!     machine gives control back. Except for GP0 writes (note 9), the
//!     words of a transfer move when it begins (U-4587).
//! 13. **Picture.** The graphics chip's registers count from the start of a
//!     line (`single-source (Mednafen)` \[3]) and its video memory is read when
//!     the horizontal blank begins (`choice`: the real chip reads during the
//!     line). Rows are counted from the end of the vertical blank.
//! 14. **Fields on the kernel.** Every line of a field comes out, as a blank
//!     border, the shown dots and a blank border. A field begins at the start
//!     of line zero. Without interlace it is progressive. With it, the field
//!     whose field bit is set holds the lower lines.
//! 15. **Sound.** The chip's 44.1 kHz samples pass the resampler of
//!     `top_audio` to the 48 kHz grid of the host. Frame n belongs to tick n
//!     of that grid, and one on a cut belongs to the next run.
//!
//! 16. **Reset button** (U-4588). The processor, the chips and the display go
//!     back to their state at power on. The memories keep their contents, and
//!     whatever is plugged in stays with its own state. Emulated time and the
//!     sound output go on. The picture starts a new field at once, and the one
//!     that was cut short does not count. All this happens as the button goes
//!     down. The time it is held is not a reset of its own (`choice`: the real
//!     line stays low until the button is up again).
//! 17. **Memory cards.** The machine holds the contents of each slot. A card
//!     that goes in counts as just plugged in, even if it was there before.
//!     The machine also holds the tag by which the host knows the card, and
//!     takes a state file only with the same cards in the slots (ADR-0070 T3).
//!     The program cannot see the tag.
//! 18. **Reading the disc.** The host fetches a frame up to 65,536 clocks
//!     before the head reads it, at the start of a part of a step. If that
//!     fails, nothing of the part has happened: the run ends at this cut with
//!     the kernel's typed media stop. The fetched frame and the failure are
//!     the host's, not machine state. A state saved at this cut loads where
//!     the disc can be read, and the next run there goes on as if the first
//!     host had read it.
//! 19. **Lid and discs.** The discs of a launch are an ordered set, and the
//!     first is in the drive at power on. The host opens the lid, moves a disc
//!     and closes it, each as an action of its own. The state holds the lid
//!     and the position of the disc in the set.
//!     A session makes these moves from the host events `DiscEjected` and
//!     `DiscIndex`, and those of the cards from `Insert` and `Attach`.
//! 20. **Power switch.** A console that is switched off and on begins at tick
//!     zero with empty memories. What is plugged in stays with its contents,
//!     the lid and the disc stay as they are, and held buttons stay held.
//! 21. **GPU revision.** The console profile selects GPU-0 for PU-7 and
//!     early PU-8, GPU-2 for later boards (GPU reference 7). The profile's
//!     explicit GPU selection also applies on reset and power cycle. Both
//!     the launch identity and the graphics chunk bind that revision so a
//!     state cannot change which chip executes an unfinished command.
//!
//! 22. **Stretches.** What devices do between two events of theirs depends
//!     on the clocks that pass and not on how they are divided. With no
//!     debugger attached, the processor therefore runs a stretch of
//!     instructions, and the devices catch up at its end. A stretch ends with
//!     the first instruction that reaches a device register, the target of the
//!     run, or the clock of the next event: a display edge, a sound sample, an
//!     interrupt of a timer, the end of a processor window, whatever the other
//!     devices wait for, and the clock from which the host has to read a frame
//!     of the disc. While a channel can run, it is one instruction. A load
//!     from the interrupt controller, the DMA controller, the status of the
//!     graphics chip, or the counter or target of a timer does not end it:
//!     only such an event changes the first three, and the devices catch up
//!     before a timer answers. Memory, picture, sound and the saved state are
//!     those of a machine that stops after each instruction.
//! 23. **Words for the graphics chip.** While a DMA write to GP0 stops the
//!     processor, the other devices and the graphics chip meet only at a
//!     display edge: there the video memory is read and the chip learns the
//!     line. Between two edges the chip therefore takes its words one after
//!     the other, each at its own clock (note 9), and the other devices then
//!     pass the same time at once. This ends with the write, the target of
//!     the run, the last word before the edge, and the clock at which another
//!     device does something or the host has to read a frame of the disc.
//!     Interrupt requests are levels that only the processor takes back, so
//!     they reach the interrupt controller together.
//! 24. **Two parts of the board.** [`CommonBoard`] has what every PlayStation
//!     design has. The CD drive, the front panel, the second serial port and
//!     the expansion connectors are the [`Console`], which stands behind
//!     [`Endpoint`]. Another design has its own endpoint, memories included.
//!
//! Debugger events and stops: [`debug`].
//!
//! # What is not written yet
//!
//! - Everything for the parallel port. A digital pad fits in either connector
//!   and a memory card in either slot.
//! - Card files. The host gives and takes the plain contents of a card.
//!
//! # Known unknowns
//!
//! - U-4501: access times. U-4521: drawing time. U-4582: unused addresses.
//! - U-4541: controller versions. U-4587: how far the processor runs during a transfer.
//! - U-4588: what the reset button leaves alone.
//!
//! # References
//!
//! 1. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/cpu.c:1220-1255,1395-1500`.
//! 2. The same, `libretro.c:1960-2420`.
//! 3. The same, `mednafen/psx/gpu.c:1227-1350`.
//! 4. `psx-spx`, "CDROM Drive" (test command),
//!    <https://psx-spx.consoledev.net/cdromdrive/>. Community specification.
//! 5. `psx-spx`, hardware-measured GPU status and draw-to-display pages:
//!    <https://psx-spx.consoledev.net/dev/ps1/gpu/status-register/> and
//!    <https://psx-spx.consoledev.net/dev/ps1/gpu/misc/>. Community
//!    specification, measured on v0 and v2 consoles.
//!
//! The first three were read for behaviour.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "bus lanes and register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]

extern crate alloc;

mod beam;
pub mod board;
mod console;
pub mod debug;
pub mod endpoint;
mod link;
mod machine;
mod output;
mod run;
mod state;
mod transfer;

#[cfg(test)]
mod endpoint_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod witness_tests;

pub use beam::Beam;
pub use board::CommonBoard;
pub use console::{Board, Console};
pub use endpoint::Endpoint;
pub use link::{LINK_SLICE_CLOCKS, LinkError, LinkedPsx};
pub use machine::{BuildError, Halt, Machine};
pub use run::{PowerOnError, Psx, PsxExt};
pub use state::{OTHER_CARD, Parameters, Scalars};
pub use top_disc::{DiscSet, LidAction, LidError};
pub use top_gte::Gte;
pub use top_psx::{
    Board as MainBoard, ConsoleProfile, ConsoleRegion, GpuGeneration, SerialPins,
    SerialTransceiver, VideoStandard,
    card::CARD_LEN,
    card_files, firmware,
    irq::Source as InterruptSource,
    link as serial_link,
    map::{RAM_LEN, RAM_WINDOW, SCRATCHPAD_BASE, SCRATCHPAD_LEN},
    pad::button,
};
pub use top_time::{PsxTimebase, PsxTimingProfile};

/// Machine tag in saved states (ADR-0053 §3).
pub const MACHINE_TAG: [u8; 4] = *b"PSX1";
/// Epoch 4 aligns `GPUSTAT.13`, `GPUSTAT.31`, and 480i `dfe = 0` row skipping
/// with hardware-measured PSX-SPX rules (notes 5–6, GPU note 22).
pub const BEHAVIOUR_EPOCH: u16 = 4;
