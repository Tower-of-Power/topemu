// SPDX-License-Identifier: MPL-2.0
//! Commodore AGA chipset: Alice (8374) and Lisa (4203).
//!
//! # Used in
//!
//! Commodore Amiga CD32 (PAL and NTSC). The same two chips are in the
//! Amiga 1200 and 4000 computers, which are outside the project's scope.
//!
//! # Overview
//!
//! Alice takes the place of Agnus: it counts the beam, owns the address
//! bus of the 2 MiB of Chip RAM, grants each colour clock to one user
//! (memory refresh, disk, audio, sprites, bit planes, the Copper, the
//! Blitter or the processor) and contains the Copper and the Blitter.
//! Lisa takes the place of Denise: it turns the bit-plane and sprite data
//! that Alice fetches into pixels through shifters, priority logic and a
//! 256-entry table of 24-bit colours. The two chips talk over the
//! register address bus with fixed slot timing, which is why they share
//! this crate (plan decision D3). Paula, the third custom chip on that
//! bus, is self-contained and has its own crate. (Consensus \[2]\[6].)
//!
//! Clocks, from the master crystal `X` (28 375 160 Hz PAL,
//! 315 000 000 / 11 Hz NTSC): colour clock `X / 8`, low-resolution pixel
//! `X / 4`, high-resolution pixel `X / 2`, super-high-resolution pixel
//! `X`. (Official \[1].)
//!
//! The crate is not complete. It holds the register map, the beam counters,
//! the owner of each DMA slot, the Copper, the bit-plane and sprite DMA, the
//! Blitter, and the parts of Lisa from the shifters to the colours. [`alice`]
//! and [`lisa::chip`] put the parts of a chip together. The rest is in the open
//! tickets of rows A and L of the plan.
//!
//! # Register map
//!
//! Offsets from `$DFF000`; every register is 16 bits. The full map with
//! owner, direction and revision is [`regs::Reg`].
//!
//! ```text
//! $000-$01E  read registers: DMA, beam position, controllers, pots,
//!            serial, disk byte, interrupts
//! $020-$03E  disk pointer and length, beam write, COPCON, serial, POTGO,
//!            strobes
//! $040-$074  Blitter
//! $078-$07E  external-logic identifiers, chip revision, DSKSYNC
//! $080-$08C  Copper locations, jump strobes, COPINS
//! $08E-$09E  display window, data fetch, DMACON, CLXCON, INTENA, INTREQ,
//!            ADKCON
//! $0A0-$0DA  four audio channels, $10 apart
//! $0E0-$0FE  eight bit-plane pointers
//! $100-$10E  BPLCON0-4, bit-plane modulos, CLXCON2
//! $110-$11E  eight bit-plane data registers
//! $120-$13E  eight sprite pointers
//! $140-$17E  eight sprites: position, control, data A, data B
//! $180-$1BE  32 colour registers (eight banks through BPLCON3)
//! $1C0-$1EE  programmable beam counters and sync, BEAMCON0, DIWHIGH,
//!            ultra-high-resolution registers
//! $1FC       FMODE
//! $1FE       no register
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Registers are read-only or write-only. Writes with a set / clear
//!    bit 15 (`DMACON`, `INTENA`, `INTREQ`, `ADKCON`) change only the bits
//!    written as ones. (Official \[1].)
//! 2. After reset the chipset behaves as the original chipset does: the
//!    AGA additions take effect only when software writes the new
//!    registers and bits. Most of the console's library relies on this.
//!    (Official \[2].)
//! 3. Colours are 24 bits wide and are loaded as two 12-bit halves
//!    through the same 32 `COLORxx` addresses: `BPLCON3` selects one of
//!    eight banks and, with `LOCT`, the low half. (Official \[2].)
//! 4. `FMODE` widens the bit-plane and sprite fetches to 32 or 64 bits.
//!    The register semantics are official \[2]; the slot pattern each
//!    mode produces is a consensus of emulators, see [`slot`] (`U-4901`).
//! 5. The delay between a register write and its first visible pixel
//!    differs per register and is not in an official document;
//!    [`lisa`] has the table of one emulator (`U-4902`).
//!
//! # Known unknowns
//!
//! - `U-4901`: hardware evidence for the fetch slots, pointer carry
//!   suppression and wide read steering of `FMODE` 1 to 3.
//! - `U-4902`: hardware evidence for Lisa's register-to-pixel delays.
//! - `U-4907`: the value read from a write-only or reserved register
//! - `U-4909`: hardware evidence for the Copper's slots.
//! - `U-4962`: details of the Blitter's B shifter, texture and fill bits.
//! - `U-4967`: a bit-plane fetch interrupted and started again in a line.
//! - `U-4968`: writes next to the DMA slot that uses the register, and the
//!   lines of the vertical blank strobes.
//! - `U-4993`: corner cases of the colour modes.
//! - `U-4994`: corner cases of sprites, collisions and the border.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd edition
//!   (Addison-Wesley, 1991): chapters 2, 3, 4, 6 and 7, appendices A
//!   and B.
//! - \[2] Commodore, specification of the advanced Amiga (AA) chip set, as
//!   retyped text dated 1993-08-24, SHA-256
//!   `c0580803da5437b7556c47874cbc6333603105195998242a71ed5cedc2ea2c8a`.
//!   It has typing errors; a claim that rests on one line of it was checked
//!   against a second place.
//! - \[6] Wikipedia, "Amiga Advanced Graphics Architecture" and "Amiga
//!   CD32".
//! - \[8] English Amiga Board forum threads documenting DMA slot,
//!   Copper and Blitter cycle diagrams measured on hardware.
//! - \[9] `WinUAE` at `07491870b61a20a4b6febf977dacbc2bec25437e`,
//!   `custom.cpp:2489-2715`, `11384-11454`. Behaviour read; no code taken.
//! - \[10] vAmiga at `6691bdd8687f3762bad7cab25feca662964dfb01`,
//!   `Core/Components/Agnus/Beam.cpp:228-268`, `AgnusRegs.cpp:141-275`.
//!   Behaviour read; no code taken.
//! - \[11] Minimig-AGA for `MiSTer` at
//!   `375e34427c1076298454fb553680e5c1afa62f77`, `rtl/agnus.v`,
//!   `rtl/agnus_bitplanedma.v`, `rtl/agnus_spritedma.v`, `rtl/denise.v`.
//!   Behaviour read; no code taken.
//!
//! Numbers 1 to 8 match the reference table of the research note
//! `docs/research/cd32/README.md`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod access;
pub mod alice;
pub mod beam;
pub mod blit;
pub mod blitter;
pub mod copper;
pub mod counter;
pub mod dma;
pub mod interrupts;
pub mod joy;
pub mod late;
pub mod light_pen;
pub mod lisa;
pub mod planes;
pub mod regs;
pub mod slot;
pub mod sprites;

#[cfg(test)]
mod tests;
