// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin machine: the assembly of ADR-0058.
//!
//! # Overview
//!
//! This crate joins the processor to the board units of `top_pippin` and
//! steps them on one clock. The units carry their own specifications; the
//! notes below cover what only the assembly decides. So far it has the
//! processor, the memories, the ROM socket, the host bridge, the interrupt
//! controller, the DMA channels and the video controller with its clock
//! generator. The other units of ADR-0058 §6 join in later steps.
//!
//! The machine counts core clocks from power on. One of them is
//! `PippinTimebase::CORE_CLOCK` ticks.
//!
//! # Register / port map
//!
//! See `top_pippin::map` for the addresses. [`reach()`] says for each unit
//! what an access to it reads or changes.
//!
//! # Behaviour and quirks
//!
//! 1. **Order** (ADR-0058 §4, tie revision 1; a `choice`). The machine runs
//!    one part of an instruction at a time. Each part starts on a core clock
//!    and makes at most one access, at its start. Before it, on the same
//!    clock, the raster runs, then the DMA channels from 0 to 10, then the
//!    processor samples its interrupt input. [`Machine::advance`] is the one place with this
//!    order; a unit that joins takes its place in the list of ADR-0058 §4.
//!    A cut ends the run before the first part that starts at or after it,
//!    so the last part may be waiting beyond it.
//! 2. **Time of an instruction.** The latency of the table in
//!    `top_ppc::timing`, its shortest value where the manual gives several
//!    (U-5015), without a pipeline, a cache or a wait of the bus (plan
//!    decision D2). An instruction that moves data spends one clock on the
//!    fetch and one on each datum, and what is left of its latency after the
//!    last. The parts of a string and of an access that crosses a page are
//!    bytes, so these take a clock for each byte, which is longer than the
//!    table says.
//! 3. **Exceptions** take three clocks to enter, as long as `sc` in the
//!    table (`choice`: the manual gives no other number).
//! 4. **Time base.** It steps on every fourth core clock since power on. A
//!    part reads the value of its first clock.
//! 5. **DMA.** A channel does at most one step in each round, and the round
//!    takes no time from the processor (`choice`, U-5058). A store to memory
//!    by a channel ends the reservation of the processor on that block.
//! 6. **Units that are not modelled.** An access to one stops the run with a
//!    [`Refusal`] that names it. It gives no invented data and no machine
//!    check. The same holds for a register of a modelled unit that no
//!    source describes, for a narrow store to the I/O controller, and for an
//!    instruction that the core does not implement. The kernel leaves the
//!    machine at the start of the part that was refused.
//! 7. **I/O controller.** Its registers are little-endian words. A load can
//!    be narrower than a word.
//! 8. **Checkstop.** The processor and its time base stand still until a
//!    reset; the DMA channels go on.
//! 9. **Reset button** (`choice`). The processor, the bridge, the interrupt
//!    controller, the channels and the video parts go back to their state at power on. The
//!    memories and the emulated clock are left alone.
//! 10. **ROM image.** This crate checks the size. The table of known images
//!     (ADR-0058 §6) belongs to the caller and does not exist yet.
//! 11. **Power management.** The machine does not act on `MSR[POW]`: the
//!     processor goes on, as if it never slept.
//! 12. **Raster.** The first pixel of line 0 starts at the write that turns
//!     the output on, and the line ends when the clock generator has given
//!     its pixels. A new pixel clock starts at the next pixel edge. A frame
//!     of another shape starts at the write that asks for it; the one it
//!     cuts short does not count (`choice`). While the output is off there
//!     is no raster and no frame.
//! 13. **Reading a line.** The machine reads the frame buffer, the colour
//!     table and the registers once for each line, at its end (`choice`:
//!     when the part reads them is not known). A change inside a line shows
//!     on all of it. A line that is not wholly inside the frame buffer is
//!     blank (`choice`).
//! 14. **Picture.** Each line has one span of blank before the shown pixels
//!     and one after them. The period of a pixel is the whole part of its
//!     ticks, so the pixels end up to one tick each before their time; the
//!     line has its exact length. No position is derived from the spans.
//! 15. **Clock generator.** The program cannot reach it before the Cuda
//!     joins, so the pixel clock stays the one of power on;
//!     [`Machine::program_clock`] stands in for the serial bus.
//! 16. **Outputs.** The switch at the back stands at VGA. A scan mode for a
//!     television stops the run with its name.
//! 17. **Memory at power on.** Not known. Both memories take the fill of
//!     ADR-0071 §2.2, which a seed decides, so that every start is the same.
//!
//! # How a run refuses
//!
//! The pattern for a unit that is decoded and not modelled:
//!
//! 1. The bus finds the unit in one table ([`reach()`]) and records a typed
//!    [`Refusal`]. It returns no value that the program can use.
//! 2. The composition says `device_can_stop` and ends the run with
//!    `RunFault::UnknownHardware` at the clock where the part started, so
//!    that the kernel leaves the machine at the last clock that is true.
//! 3. [`PippinExt::pippin_refused`] gives the desktop the unit, the address
//!    and the program counter. The report is not part of the saved state.
//!
//! # Known unknowns
//!
//! - U-5001: revision of the processor; [`PROCESSOR_REVISION`] is assumed.
//! - U-5015: clocks of a multiply. U-5020: clock tree.
//! - U-5022: memory of the models other than the Atmark, which are refused.
//! - U-5023: interrupt of the video controller; none is raised.
//! - U-5024: what the DMA part does beyond the reference.
//! - U-5040: pixel clocks and timing. U-5041: television output.
//! - U-5058: how long the DMA channels hold the bus.
//!
//! # References
//!
//! 1. ADR-0058, `docs/adr/0058-pippin-family.md`: time (§2), identity (§3),
//!    order inside a step (§4) and what the first machine refuses (§6).
//! 2. The references of `top_ppc` and `top_pippin`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "bus lanes and register fields are explicit fixed-width bit patterns"
)]

extern crate alloc;

mod beam;
mod board;
mod machine;
mod output;
mod reach;
mod run;
mod state;

#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;

pub use beam::Beam;
pub use board::Board;
pub use machine::{BuildError, Machine, Stop};
pub use reach::{Master, Reach, Refusal, Refused, reach};
pub use run::{Pippin, PippinExt, PowerOnError};
pub use state::{Parameters, Scalars};

/// Machine tag in saved states (ADR-0058 §3).
pub const MACHINE_TAG: [u8; 4] = *b"PIPN";
/// First behaviour profile of the console (ADR-0058 §3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// Lower half of the processor version register (U-5001).
pub const PROCESSOR_REVISION: u16 = 1;
