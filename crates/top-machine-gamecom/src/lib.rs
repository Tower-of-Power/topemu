// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Game.com Pocket Pro: the assembled console.
//!
//! **Used in** both models of [`top_gamecom::profile::Model`].
//!
//! # Overview
//!
//! [`Machine`] runs the board of [`top_gamecom`] on the time grid of
//! ADR-0052 and sends picture, sound and serial transitions to a [`Sink`].
//! One tick is half a main-oscillator period.
//!
//! # Register / port map
//!
//! The SM8521 supplies the picture and mono sound \[5]\[6].
//!
//! ```text
//! 0010h, 0012h   IE0, IF0 bit 0   LCD enable and request (vector 100Eh)
//! 0024h          MMU0             first write replaces the internal ROM
//! 0030h..0032h   LCC, LCH, LCV    display, line length and frame timing
//! 0040h          SGC              master, direct output and channel enables
//! 0042h, 0044h   SG0L, SG1L       wave levels
//! 0046h..0049h   SG0T, SG1T       two 12-bit time constants, high byte first
//! 004Eh          SGDA             direct output
//! 0060h..007Fh                    two banks of 32 four-bit samples
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Order inside a step.** The processor runs one instruction, then the
//!    peripherals advance by its length. A sound register or the D/A
//!    register is heard at the end of the instruction that wrote it. No
//!    source gives the time of an access inside an instruction (U-4421).
//! 2. **Picture.** The panel is driven one column at a time. A column shows
//!    video RAM and the LCD registers as they are when its line starts,
//!    seen after the instruction in which that happens (`inferred`,
//!    U-4430). A picture is complete when the vertical blank starts, or
//!    with no blank lines when the first line starts again.
//! 3. **Short pictures.** With the vertical size set to 100 or 160 lines
//!    the other columns are not driven and are not given.
//! 4. **Oscillator off.** While the main oscillator stands still the LCD
//!    controller and the sound generator do too, so there is no column and
//!    no wave. A write to the D/A register is still heard.
//! 5. **Runs.** A run ends at the first step boundary at or after its
//!    target. Where a run is cut does not change what comes out.
//! 6. **Unknown instruction.** The console stops at an instruction that no
//!    source explains and reports it (U-4422).
//!
//!    In a kernel run the machine stays at the tick where the instruction
//!    would start, and the outcome is unknown hardware.
//! 7. **State.** A cut is exclusive. The instruction that starts before it
//!    runs to its end, so the machine can be ahead of its cut by less than
//!    the longest instruction. Unit paths are those of ADR-0052 §3 and the
//!    layouts are in `schemas/gamecom.lock`. The UART in `GCMC` already
//!    holds the receive level and both shifts in progress. The connector
//!    and the plain ROM cartridges have no additional state.
//! 8. **Power-on.** Internal and video RAM start at zero. The console's
//!    extended RAM starts at zero or with the complete 8 KiB image in
//!    ascending CPU address order, before the first step. It belongs to
//!    the saved state and is independent of cartridge identity. This is
//!    the persistence policy of \[4], subject to U-4451.
//! 9. **Serial connector.** Standalone receive changes apply at the next step
//!    boundary, like the keys. A CPU write drives the transmit pin before
//!    the peripherals advance, at the start of that step (ADR-0052 §4,
//!    U-4421). Each subsequent transition is timed to the timer 0 match
//!    that shifts the bit, even within a single instruction \[3].
//!    On the bench, [`LinkedGamecom`] holds timer 0 and the UART at the
//!    exclusive cut. An arriving level precedes a coincident timer match.
//!    A step that changes the clock finishes at its old rate \[1].
//! 10. **Wave timing.** Each sample lasts the time constant less one in
//!     main periods \[5]. A reload inside a writing instruction still uses
//!     the previous constant. The current sample finishes its interval.
//!     A reload due exactly at the boundary uses the new value on the next
//!     step (`inferred` from note 1 and \[1], U-4440).
//! 11. **LCD wake.** With blank lines, the start of blank completes the
//!     picture and raises IF0 bit 0 together (`inferred`, U-4430). With
//!     IE0 bit 0 set this ends HALT. A handler can change the next picture
//!     and write the D/A register during the blank \[6]. Without blank
//!     lines, picture completion alone does not wake the processor.
//! 12. **Launch identity.** Both models have four manifest entries in order:
//!     internal ROM, system ROM, slot one and slot two. Each holds the
//!     SHA-256 and length of the supplied image, before address mirroring.
//!     An empty or absent slot has a zero digest and length. The model
//!     distinguishes an empty second slot from a console with none. The
//!     three RAM blocks belong to the board at path zero, with keys 1, 2
//!     and 3 for internal, video and extended RAM respectively \[7]\[8].
//! 13. **Boot mapping on restore.** Until the first MMU0 write, the page
//!     stays at its reset value of zero and no prefetch is pending. Even a
//!     write of zero switches to external memory and arms the one-byte
//!     overlap. The page alone cannot identify the mapping \[9].
//! 14. **Public output.** Both consoles use the same time domain (19)
//!     and native LCD source (24). A tagged sample keeps the drive level
//!     in the low bits. Tint belongs to the host. The nominal picture
//!     duration uses the observed horizontal and vertical settings
//!     (`single-source`, U-4430). It sets the host cadence only. The
//!     running controller always uses its live registers \[6]\[10].
//!
//! # Not here yet
//!
//! Debugger stops and bus events.
//!
//! # Known unknowns
//!
//! - U-4421: instruction lengths.
//! - U-4422: instructions without a source.
//! - U-4430: LCD timing.
//! - U-4440: wave frequency and phase after a time constant write.
//! - U-4451: extent of the battery-backed memory on each model.
//! - U-4455: cable wiring and protocols.
//! - U-4456: serial sampling phase and error behaviour.
//!
//! # References
//!
//! 1. `docs/adr/0052-gamecom-family.md`, sections 2, 4 and 5.
//! 2. The specifications of `top-sm85`, `top-sm8521` and `top-gamecom`, with their
//!    citations.
//! 3. Sharp SM8521 UART timing, `crates/top-sm8521/src/lib.rs:189-197`
//!    (`official`).
//! 4. Board quirk 7, `crates/top-gamecom/src/lib.rs:72-81`, and console
//!    file policy, `docs/adr/0070-save-media.md:703,829-835`.
//! 5. Sharp SM8521 data sheet pp. 41–44, `crates/top-sm8521/src/lib.rs:54-58,64,161-174`
//!    (`official` for registers and sample duration).
//! 6. Sharp SM8521 data sheet pp. 23–26, 34, 37–38,
//!    `crates/top-sm8521/src/lib.rs:48-50,71,98-105,119-123,183-188` (`official`).
//! 7. State contract, `docs/adr/0052-gamecom-family.md:75-97` and
//!    `docs/specs/STATE-FILE-FORMAT.md:70-96` (project policy).
//! 8. Board memory and model, `crates/top-gamecom/src/board.rs:263-275`
//!    and `crates/top-gamecom/src/profile.rs:19-40` (project model).
//! 9. Sharp SM8521 data sheet pp. 45–46, `crates/top-sm8521/src/lib.rs:130-140`
//!    (`official` for the switch and prefetch), and reset state in
//!    `crates/top-sm8521/src/mmu.rs:27-34` (project model).
//! 10. `docs/adr/0052-gamecom-family.md:42-59,84-86` (project contract),
//!     `docs/unknowns/U-4430-gamecom-lcd-timing.md:11-14` (observed settings).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod link;
mod machine;
mod run;
#[cfg(test)]
mod run_tests;
mod state;
#[cfg(test)]
mod tests;

pub use link::{LinkError, LinkedGamecom};
pub use machine::{
    LCD_SOURCE, LaunchError, Machine, Media, NOMINAL_FIELD_TICKS, Sink, TICKS_PER_PERIOD,
    TICKS_PER_SECOND, lcd_pixels,
};
pub use run::{Gamecom, GamecomExt, PowerOnError};
pub use state::{Parameters, Scalars};
pub use top_gamecom::{
    MACHINE_TAG,
    board::{Board, EXTENDED_RAM_LEN, FirmwareError, INTERNAL_RAM_LEN, SerialPins, Unsupported},
    cartridge::{Cartridge, CartridgeError, Header},
    input::{Inputs, Key, Pointer, STYLUS_DOWN, Zone, sense, zone},
    link as serial_link,
    map::{EXTERNAL_ROM_LEN, INTERNAL_ROM_LEN, VIDEO_RAM_LEN},
    profile::{FIRMWARE, Firmware, FirmwareRole, Model, SCREEN_HEIGHT, SCREEN_WIDTH},
};
pub use top_sm85 as cpu;
pub use top_sm8521 as mcu;
pub use top_sm8521::{lcd::ROWS, sound::MAX_LEVEL};
pub use top_time::GamecomTimebase;

/// Behaviour profile of the console (ADR-0052 §3).
/// Epoch 2 adds the SM8521 MMU0 one-byte internal-ROM prefetch overlap
/// (data sheet p. 46, issue #4345).
/// Epoch 3 keeps an externally driven serial input across a reset.
/// Epoch 4 applies wave time constants at instruction end and holds the
/// current sample for constants below two.
pub const BEHAVIOUR_EPOCH: u16 = 4;
