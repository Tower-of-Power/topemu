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
//! [`Machine`] runs the board in steps and [`Wswan`] puts it on the kernel,
//! with the time, the identity and the order of events of ADR-0051. One tick
//! is a crystal period, a quarter of a processor clock.
//!
//! The bench can connect two serial ports. Bandai 2001, Bandai 2003 and KARNAK
//! cartridge mappers are modelled.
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
//!    internal RAM and holds the processor from the end of the instruction:
//!    `5 + 2 x words` clocks, a step for the set-up time and one for each
//!    word. A source on the save RAM window, or on cartridge ROM while the
//!    bus is 8-bit or has the wait state, stops the transfer, also in the
//!    middle (research section 10). `inferred`, not stated by the page as
//!    digested: the source, destination and length ports count as it runs, so
//!    a completed transfer leaves a length of zero; a stopped transfer costs
//!    for the words it did copy, and one that cannot start costs nothing; a
//!    source on the boot ROM stops it.
//! 7. **EEPROM.** The internal part (ports `0xBA-0xBE`) and the one of a
//!    cartridge (`0xC4-0xC8`) share the word-level sequencer of
//!    `top_wswan::eeprom`. An operation completes at the control write
//!    (U-4375). A colour chip in mono mode takes the short commands of the
//!    mono chip's part. The internal part starts with a default owner, and
//!    without a boot ROM enabled for writes. Kept bytes precede the boot
//!    writes that record this cartridge. `single-source (Mesen2)`.
//! 8. **Serial port.** A byte takes ten bits of the selected speed, counted
//!    at the end of each processor step. The send interrupt holds while the
//!    port is on and its buffer is empty (`top_wswan::serial`, U-4378).
//!    On the bench the UART advances only through the published cut. A
//!    processor step that crosses it owes the remaining UART clocks before
//!    the next step can start. The difference between the saved board clock
//!    and the cut gives this debt exactly. See [`link`] for the wire order.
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
//! 12. **State.** A cut is exclusive. The step that starts before it runs to
//!     its end, so the machine can be ahead of its cut by less than the
//!     longest step. Unit paths are those of ADR-0051 §3 and the layouts are
//!     in `schemas/wswan.lock`; the processor's is in `schemas/shared.lock`.
//!     The sound samples of a run are output and not state. The ends of the
//!     last two fields are state.
//! 13. **Reset** is power off and on ([`Machine::reset`]): the console has no
//!     reset button.
//! 14. **Output** (ADR-0051 §6). A field is the picture at the end of line
//!     144 or of a shorter frame: 144 rows of 224 dots, a row each line, from
//!     the line after the one that composed it. Rows that a short frame did
//!     not reach are white, at the time they would have had. The machine
//!     delivers every field when it ends, so a field is always whole. Sound is
//!     the 24 kHz output of the chip on a grid from power-on, each sample
//!     twice. Linked steps finish and drain every due sound window before
//!     a host event or speculative checkpoint (ADR-0040 §2.7 C6).
//!     A power cycle starts a new window of the sound unit, and the
//!     sound goes on without a gap.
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
//! - U-4385: link receive phase and UART reconfiguration during a frame.
//! - U-4387: KARNAK ADPCM conversion latency, `0xD7`/`0xD8` readback, timer
//!   pulse/reload details and physical GPO/Self-Flash pins.
//! - U-4388: Pocket Challenge V2 PCB startup state and absent EEPROM behaviour.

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
pub mod debug;
mod machine;
mod output;
mod run;
#[cfg(test)]
mod run_tests;
mod state;
#[cfg(test)]
mod tests;

pub use board::Board;
pub use cartridge::Cartridge;
pub use machine::{Machine, TICKS_PER_CLOCK};
pub use output::{FIELD_TICKS, ROW_DOTS, ROWS};
pub use run::{PowerOnError, Wswan, WswanExt};
pub use state::{Parameters, Scalars};
pub use top_wswan::{
    MACHINE_TAG,
    cart::{Footer, Mapper, SaveType},
    eeprom::default_owner,
    karnak::Karnak,
    keys::{Button, Held},
    model::Model,
    rtc::{CLOCK_RATE as RTC_HZ, S3511a, new_clock},
    serial::link,
    timing::MASTER_HZ,
};

/// Behaviour profile of the console (ADR-0051 §3). Epoch 2 moved the clock
/// to `top-s3511a`. Epoch 3 corrects stopped timers and sweep period writes
/// without changing the saved fields. Epoch 4 wires KARNAK extended banking,
/// timer and ADPCM state (`WSMP` v2).
pub const BEHAVIOUR_EPOCH: u16 = 4;
