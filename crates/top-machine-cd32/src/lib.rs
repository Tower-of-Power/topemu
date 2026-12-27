// SPDX-License-Identifier: MPL-2.0
//! Commodore Amiga CD32 machine: the assembly of ADR-0057.
//!
//! # Overview
//!
//! This crate wires the processor to the board of `top_cd32` and runs all chips
//! one colour clock at a time. The chips carry their own specifications; the
//! notes below cover what only the assembly decides.
//!
//! # Register / port map
//!
//! See `top_cd32::map`. The ports as the processor sees them:
//!
//! ```text
//! unit                               port     when the cycle ends
//! Chip RAM                           32 bits  slot of Alice, `top_aga::access`
//! custom registers, identification   16 bits  slot of Alice
//! interface adapters                 16 bits  E clock, `top_cia8520::access`
//! ROMs                               16 bits  after its shortest time
//! Akiko, and addresses without unit  32 bits  after its shortest time
//! CPU space (FC=7)                   AVEC for IACK, BERR for BKPT
//! $DFF09A / $DFF09C                  INTENA / INTREQ (Paula, set/clear)
//! $DFF01C / $DFF01E                  INTENAR / INTREQR (read back)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Order.** `slot::step` is one colour clock, in the order of ADR-0057 §4.
//!    A run stops before the first step at or after its target, so nothing has
//!    happened at or after a cut.
//! 2. **Interface adapters.** Each has eight data lines, CIA-A on the odd bytes
//!    and CIA-B on the even ones, and the pair answers as a port of 16 bits: a
//!    word access is one cycle. The processor puts a single byte on both halves
//!    of the bus, so a byte written to an address of the other half reaches the
//!    register too. A byte read there gives 0 and does not touch the register.
//!    (Single source \[1] `cia.cpp:2652-2925`; official \[2] section 5.2.1 for
//!    the byte on both halves.)
//! 3. A byte written to a custom register is on both halves of the word, for the
//!    same reason.
//! 4. A read of a strobe register triggers it, since the address alone does. A
//!    read of a write-only register gives 0 and writes nothing (`U-4907`).
//! 5. The identification port shifts one bit out for each read, the highest
//!    first, and then zeros. A write starts again. (Single source \[1]
//!    `gayle.cpp:827-846`.)
//! 6. Akiko's converter takes only accesses of a whole long word here; smaller
//!    ones read 0 and write nothing (`U-4911`).
//! 7. Akiko sends its vertical count to CIA-A every 313 lines, on both
//!    standards, and not from the vertical sync. The other rate, 262 lines,
//!    belongs to bit 23 of the control register of the drive, which is not
//!    there yet; it is 0 after reset. (Single source \[1] `custom.cpp`, see the
//!    header of `top_cd32`; `U-4904`.)
//! 8. **Power on.** Chip RAM holds the fill of the kernel, the save memory is
//!    erased, and everything else is in its reset state. The processor reads
//!    its stack pointer and its start address from the Kickstart ROM, which
//!    answers at address 0.
//! 9. **Reset.** The reset button brings every chip to its reset state. Memory,
//!    the position in the E clock and what is in the ports stay. (Choice for the
//!    E clock.)
//! 10. **Lock.** Alice gives slots to DMA while the processor holds the lock of
//!     a read-modify-write instruction, quirk 5 of `top_aga::access`.
//! 11. **Light pen.** The fire pin of port 2 is also the light-pen pin of
//!     Alice, whoever drives it, the shift clock of a pad included. See
//!     `top_aga::light_pen`.
//! 12. **DMA.** At line start Alice latches Paula's disk and audio requests.
//!     Each grant moves one word. An audio restart reloads the pointer
//!     after the fetch. With no drive a disk read supplies zero and a write
//!     discards the word. See `top_aga::dma` and `top_paula::disk`.
//! 13. **Interrupts.** The Copper writes `INTREQ` in its slot. Alice's
//!     vertical strobe and Blitter completion reach Paula with the other
//!     hardware requests before CPU sampling. An IPL change from a register
//!     write reaches the CPU halfway through the colour clock (single
//!     source \[1], `U-4995`). Two equal CPU samples qualify a level, even
//!     during a wait. (Official \[2] §6.1.9, \[3] chapter 7.)
//! 14. **Acknowledge.** CPU space bypasses the memory map. The stock board
//!     autovectors to 24 + the accepted level. The acknowledge leaves
//!     Paula's request set for software to clear. Without a breakpoint
//!     responder a BKPT acknowledge ends in a bus error. (Official \[2]
//!     §§5.4.1–5.4.2 for the cycles, \[3] chapter 7 for interrupt handling.
//!     The minimum response time is a model choice, `U-4908`.)
//!     A `MOVES` with function code 7 is a separate CPU-space access.
//!     Until general bus faults are modelled, it gets the unmapped
//!     response of zero on reads and no effect on writes (`U-4907`).
//! 15. **Picture.** [`video`] observes the output of Lisa in item 5 of
//!     the existing step. The caller owns the field buffers and index.
//!     `top-session` resolves the result for the host (M-7).
//!
//! # What is not written yet
//!
//! - Sound output (M-8).
//! - Remaining instruction dispatch and general bus faults in the CPU.
//! - The drive and the interrupt of Akiko (K series), the keyboard and the
//!   expansion connector.
//! - Speed: every chip runs in every colour clock.
//!
//! # Known unknowns
//!
//! - `U-4904`: wiring of the CIA pair, with the source of the vertical count.
//!   `U-4907`: reads that no unit answers. `U-4908`: time of the processor's
//!   transfers. `U-4911`: small accesses to the converter. `U-4964`: phase of
//!   the adapters' accesses. `U-4995`: sub-slot interrupt timing.
//!
//! # References
//!
//! - \[1] `WinUAE`, at the revision pinned in
//!   `docs/research/cd32/references.md`. Interrupt timing in
//!   `custom.cpp:3363-3480`, also cited by `top_paula`.
//! - \[2] Motorola, *MC68020/MC68EC020 User's Manual*.
//! - \[3] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd ed.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod bus;
mod machine;
mod run;
mod slot;
mod state;
#[cfg(test)]
mod testing;
pub mod video;

pub use machine::{Launch, LaunchError, Machine};
pub use run::{Cd32, Cd32Ext, HostError};
pub use state::{Parameters, Scalars};
pub use top_cd32::pad::Buttons;
pub use top_cd32::port::{Device, Held, direction};
pub use top_cd32::{MACHINE_TAG, Standard, firmware};

/// Epoch of machine behaviour for savestate compatibility (ADR-0057 §3).
pub const BEHAVIOUR_EPOCH: u16 = 6;
/// Revision of the order of a step (ADR-0057 §4).
pub const TIE_REVISION: u16 = 1;
