// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin machine: the assembly of ADR-0058.
//!
//! # Overview
//!
//! This crate joins the processor to the board units of `top_pippin` and
//! steps them on one clock. The units carry their own specifications; the
//! notes below cover what only the assembly decides. So far it has the
//! processor, the memories, the ROM socket, the host bridge, the interrupt
//! controller, the DMA channels, the video controller with its clock
//! generator, the VIA with the Cuda, the controller ports, the SCSI
//! controller with an empty CD-ROM drive, and the audio codec. The other units of ADR-0058 §6 join
//! in later steps.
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
//!    clock, the devices run, then the DMA channels from 0 to 10, then the
//!    processor samples its interrupt input. Among the devices the raster
//!    comes before the Cuda and the VIA, and the CD-ROM drive before its SCSI
//!    controller. No other two have a line to each other, so nothing can tell
//!    their order. [`Machine::advance`] is the one place with this order; a
//!    unit that joins takes its place in the list of ADR-0058 §4.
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
//!    be narrower than a word. The same holds for the audio codec.
//! 8. **Checkstop.** The processor and its time base stand still until a
//!    reset; the DMA channels go on.
//! 9. **Reset button** (`choice`). The processor, the bridge, the interrupt
//!    controller, the channels and the video parts go back to their state at
//!    power on, and the VIA, the Cuda, the SCSI controller, the CD-ROM
//!    drive and the audio codec take their reset. The memories, the emulated
//!    clock, the sound on its way to the host and what the battery keeps are
//!    left alone.
//! 10. **ROM image.** This crate checks the size. The table of known images
//!     (ADR-0058 §6) belongs to the caller (`top_content::firmware::pippin`).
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
//! 15. **Clock generator.** The program reaches it through the serial bus of
//!     the Cuda (note 21). The raster runs to the tick of each byte there.
//! 16. **Outputs.** The switch at the back stands at VGA. A scan mode for a
//!     television stops the run with its name.
//! 17. **Memory at power on.** Not known. Both memories take the fill of
//!     ADR-0071 §2.2, which a seed decides, so that every start is the same.
//! 18. **VIA and Cuda.** Each counts the edges of its own clock from tick
//!     zero; an edge belongs to the first tick at or after it. They run to
//!     each change that they make on their own and to each access. The VIA
//!     answers accesses of one byte, anywhere in the 512 bytes of a
//!     register. An access takes no longer than one to memory: the wait for
//!     the clock of the chip is not modelled (`choice`).
//! 19. **Pins of the VIA.** Beside the wires in `desktop.rs`, nothing is known
//!     to be connected, and those pins are high (`choice`).
//! 20. **Controller ports.** Both are empty at power on. The host plugs a unit
//!     in or takes it out at a cut, and gives its input there. Either takes
//!     an `AppleJack`, an ADB keyboard or a mouse (see [`applejack`]). The
//!     reset button and the power switch leave the units alone (`choice`).
//! 21. **Serial bus.** The first byte of a write to the clock generator selects a
//!     register, and each further byte, in both directions, goes to the next
//!     one. A register that does not exist does not acknowledge (`choice`).
//!     The television encoder acknowledges what is written and has no effect
//!     while the switch stands at VGA; it does not answer a read (`choice`,
//!     U-5041). There is no other device.
//! 22. **Power switch.** The restart command of the Cuda resets the machine as
//!     the button does. After the power off command the machine stands still
//!     behind the same reset, and the Cuda goes on; the button starts it
//!     again (`choice`). The time for a start by the clock is kept and not
//!     acted on.
//! 23. **Clock and parameter memory.** The battery keeps both ([`Launch`]).
//!     The clock of a new console starts at the date of the session.
//! 24. **SCSI controller.** The CD-ROM drive is unit 3 on the second
//!     controller of the I/O controller (U-5055), alone on its bus. The chip
//!     answers accesses of one byte in the first 256 bytes of its block, and
//!     the low four address bits select nothing. The first controller is not
//!     modelled.
//! 25. **DMA of the disc.** Channel 10 and the SCSI controller move at most
//!     one byte in a round (`choice`; the reference moves two).
//! 26. **Drive.** `disc.rs` has its identity (U-5056). The first disc of the
//!     launch is in it at power on. The user opens and closes the tray at a
//!     cut and changes the disc while it is open; a program can open it too,
//!     and can lock it against the button. The reset button and the power
//!     switch leave the tray as it is (`choice`). When the host cannot read
//!     the disc, the run ends before the part that needed it, and it can go
//!     on from there once the disc can be read.
//! 27. **Samples.** The codec takes a sample at each whole multiple of its
//!     present sample period since power on, so a new rate starts at the next
//!     multiple of the new period (`choice`). Each channel has a buffer of one
//!     sample: the output channel fills it as soon as it is empty, and the
//!     input channel gets the sample that the codec has put there. A sample
//!     that finds the input buffer in use is lost, and an output buffer that
//!     is not full gives silence (`choice`, U-5050).
//! 28. **Sound of the console.** It is output A of the codec (`reference`:
//!     MAME has no other; U-5050). The mean level over each 1/44,100 s goes
//!     through the filter of `top_audio` to the 48 kHz grid of the host. Frame
//!     n belongs to tick n of that grid, and one on a cut belongs to the next
//!     run. The sound of a disc is added in front of the filter, at the level
//!     that the drive gives out: one sample for each 1/44,100 s, taken at its
//!     end (`reference`: MAME joins the drive to the speaker at full level).
//!     No register of the codec changes it (`choice`, U-5050).
//! 29. **Not there yet.** The codec asks for no interrupt, and its input gives
//!     silence.
//! 30. **Flash storage.** `flash.rs` has its wires (U-5080). It keeps its
//!     power through the reset button and the power off command, so an erase
//!     goes on and a mode stays (`choice`; the chip has no reset line).
//! 31. **Serial controller.** Both layouts of its registers reach the one
//!     chip, in accesses of one byte; the low address bits that a layout does
//!     not use select nothing. The chip has its clocks, so what a program sends
//!     leaves in the time of the line, to nobody. No modem line is active.
//! 32. **Its interrupts.** The I/O controller has one input for each channel. It
//!     is active while the chip asks for an interrupt and that channel has one
//!     pending (`choice`: in the reference the one output of the chip drives
//!     both; U-5032).
//! 33. **Its DMA.** An output channel moves a byte when the request output of
//!     the chip asks for it, on either of the two pins that can have the
//!     transmit request; an input channel on the one that can have the receive
//!     request (`choice`, U-5032).
//! 34. **`LocalTalk` support.** The abort detector reports as soon as it is on,
//!     whatever is sent, as in both references. The enhancement registers and
//!     the recovery count keep their value and do nothing (`choice`; the
//!     references differ on the width of the count; U-5032).
//! 35. **Bus observation.** [`observe`] records the processor and DMA accesses
//!     of each retained part at its start, in completion order.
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
//! - U-5001: revision of the processor; [`PROCESSOR_REVISION`] is that
//!   of one console.
//! - U-5015: clocks of a multiply. U-5020: clock tree.
//! - U-5022: on-board RAM confirmation for `@WORLD` and `KMP 2000`, and bank
//!   aliases.
//! - U-5083: undocumented hardware strap differences across `Atmark`,
//!   `@WORLD` and `KMP 2000`.
//! - U-5023: which bit of the video controller is the vertical blank, and
//!   how it is cleared.
//! - U-5024: what the DMA part does beyond the reference.
//! - U-5028, U-5031: details of the VIA and of the Cuda.
//! - U-5030: details of the serial chip. U-5032: what the board has around it.
//! - U-5040: pixel clocks and timing. U-5041: television output.
//! - U-5050: details of the audio codec and what its outputs drive.
//! - U-5055: which controller has the drive. U-5056: identity of the drive.
//! - U-5058: how long the DMA channels hold the bus.
//! - U-5066: details of the `AppleJack`. U-5067: ADB keyboard and mouse.
//! - U-5080: wires and use of the flash storage.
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

pub mod applejack;
mod beam;
mod board;
mod clock;
mod desktop;
mod disc;
mod flash;
mod machine;
pub mod observe;
mod output;
mod reach;
mod run;
mod serial;
mod sound;
mod state;

#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;

pub use beam::Beam;
pub use board::Board;
pub use desktop::Desktop;
pub use disc::{Disc, TrayError};
pub use flash::Storage;
pub use machine::{BuildError, Launch, Machine, Stop};
pub use reach::{Master, Reach, Refusal, Refused, reach};
pub use run::{Pippin, PippinExt, PowerOnError};
pub use serial::Serial;
pub use sound::Sound;
pub use state::{Parameters, Scalars};
pub use top_cuda::Kept;
pub use top_disc::{DiscSet, Lid, LidAction};
pub use top_pippin::{
    map::ROM_BYTES,
    model::{EXPANSION_MIB, Model, TvStandard},
};

/// Machine tag in saved states (ADR-0058 §3).
pub const MACHINE_TAG: [u8; 4] = *b"PIPN";
/// First behaviour profile of the console (ADR-0058 §3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// Lower half of the processor version register (U-5001).
pub const PROCESSOR_REVISION: u16 = 0x0302;
