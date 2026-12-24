// SPDX-License-Identifier: MPL-2.0
//! # Bandai WonderSwan family board
//!
//! ## Overview
//!
//! One system chip (ASWAN, SPHINX or SPHINX2) holds the V30MZ processor, the
//! video and sound units, the interrupt controller, two timers, the key
//! matrix, the serial port and the internal RAM. The only other parts on the
//! bus are the cartridge and the boot ROM. The hardware research is
//! `docs/research/wswan/README.md`; each unit's specification is the header
//! of its module in `top-wswan`, and the processor's is the header of
//! `top-v30mz`.
//!
//! ## State of this crate
//!
//! This is the staged assembly of the first run (plan ticket MACH1, part):
//! the board that answers the processor's memory and port accesses, and a
//! plain line and frame loop. It was written without a compiler and is not a
//! workspace member.
//!
//! Not here yet, in the order of the plan:
//!
//! - the kernel contract (`top-core` composition, machine owner and board
//!   traits, the time domain for 12 288 000 Hz, the state file), which needs
//!   the numbers the architecture guardian assigns at integration;
//! - the other end of the serial cable, and the KARNAK ports, which read as
//!   open bus.
//!
//! ## Behaviour and quirks
//!
//! 1. **Line events.** At the start of each line the board advances the line
//!    counter, raises the line-match interrupt when the counter equals port
//!    `0x03`, and at line 144 raises the vertical blank interrupt, ticks the
//!    vertical timer and raises the key interrupt when a selected button was
//!    pressed since the last check. The horizontal timer ticks at clock 224.
//!    An event takes effect at the end of the processor step that reaches
//!    it. `single-source (Mesen2)` (U-4363, U-4373).
//! 2. **Frame length** follows the last-line register (`0x16`), 158 at
//!    power-on. A frame that does not reach line 144 has no vertical blank,
//!    vertical timer or key interrupt. `single-source (Mesen2)` (U-4364).
//! 3. **Open bus.** An unmapped port reads `0x90` on the mono chip and on the
//!    colour chips in mono mode. In colour mode it reads `0x00`. The ports
//!    without a register are those of `top_wswan::map::soc_port_exists`, and
//!    the DMA registers read zero in mono mode. Memory
//!    with nothing behind it reads [`board::OPEN_MEMORY_VALUE`].
//!    `single-source (Mesen2)` (U-4376).
//! 4. **Wait states and bus widths.** One clock is added for a cartridge ROM
//!    access when port `0xA0` bit 3 is set, for a save RAM access on the mono
//!    chip or when port `0x60` bit 1 is set, and for a cartridge port when port
//!    `0x60` bit 3 is set. `inferred` from the access-time column of the memory
//!    map. A word on an 8-bit bus is two accesses, each with its wait state:
//!    the save RAM, the cartridge ports, and the ROM when port `0xA0` bit 2 is
//!    clear. `single-source (Mesen2)`. Instruction fetches follow the same
//!    rules.
//! 5. **Picture.** A line is composed at clock 224 from registers latched
//!    when it started, and shown dot by dot during the next line;
//!    `top_wswan::video::beam` has the schedule. The picture and the sprite
//!    table copy catch up to the clock of each access that changes what they
//!    read: a display port, the palette RAM, and any internal RAM during line
//!    144. Layers see the RAM as it is at the end of the processor step that
//!    reaches clock 224. Without a boot ROM the panel starts switched on.
//!    `single-source (Mesen2)` (U-4363, U-4364).
//! 6. **General DMA** (colour chips, in colour mode only). Setting bit 7 of
//!    port `0x48` copies words from cartridge ROM or internal RAM into
//!    internal RAM, and the processor pays `5 + 2 x words` clocks. A source on the save RAM window,
//!    or on cartridge ROM while the bus is 8-bit or has the wait state, stops
//!    the transfer, also in the middle (research section 10). `inferred`,
//!    not stated by the page as digested: the source, destination and length
//!    ports end at their running values, so a completed transfer leaves a
//!    length of zero; a stopped transfer costs for the words it did copy; a
//!    source on the boot ROM stops it. The transfer happens whole at the
//!    write, not spread over its clocks.
//! 7. **EEPROM.** The internal part (ports `0xBA-0xBE`) and the one of a
//!    cartridge (`0xC4-0xC8`) share the word-level sequencer of
//!    `top_wswan::eeprom`. An operation completes at the control write
//!    (U-4375). A colour chip in mono mode takes the short commands of the
//!    mono chip's part. The internal part starts with a default owner, and
//!    without a boot ROM enabled for writes; nothing persists it yet (kernel
//!    gap 4). `single-source (Mesen2)`.
//! 8. **Serial port.** A byte takes ten bits of the selected speed, counted
//!    at the end of each processor step. The send interrupt holds while the
//!    port is on and its buffer is empty (`top_wswan::serial`, U-4378).
//! 9. **Sound.** The unit runs behind the processor and catches up to the
//!    clock of each access to its ports, to the ports of its DMA unit and to
//!    the wave table (`top_wswan::sound::unit`). While the sound DMA is on it
//!    follows every processor step: a byte costs the processor 7 clocks, more
//!    from a slow source, which are charged to the access or step after it.
//!    `single-source (WSdev)` for the cost, `single-source (Mesen2)` for the
//!    place in the window.
//! 10. **Cartridge.** The footer names the mapper chip and the save hardware
//!     ([`cartridge`]). Ports of a part the board does not have read as open
//!     bus. The clock and the flash follow the processor step by step; the
//!     cartridge interrupt changes at the end of a step. The footer cannot
//!     name the flash, so [`Cartridge::fit_flash`] asks for it.
//! 11. **Start.** With a boot ROM image the processor starts in it. Without
//!     one the machine is in the state the boot ROM leaves ([`boot`]).
//!
//! ## Known unknowns
//!
//! - U-4363: clock of the video events inside a line.
//! - U-4364: effect of the frame length registers.
//! - U-4375: internal EEPROM busy time and write enable at power-on.
//! - U-4376: open-bus values outside the documented case.
//! - U-4378: serial buffer behaviour at the edges.
//! - U-4379: bits of the sound test port.
//! - U-4380: cartridge pins at power-on.
//! - U-4381: divider and interrupt details of the clock.
//! - U-4382: details of the flash.
//! - U-4383: the rest of the state the boot ROM leaves.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "port numbers and register halves are explicit fixed-width bit patterns"
)]

extern crate alloc;

pub mod board;
pub mod boot;
pub mod cartridge;
mod machine;

#[cfg(test)]
mod tests;

pub use board::Board;
pub use cartridge::Cartridge;
pub use machine::Machine;
pub use top_wswan::MACHINE_TAG;
