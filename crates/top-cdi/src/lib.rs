// SPDX-License-Identifier: MPL-2.0
//! # Philips CD-i player board (Mono-I)
//!
//! ## Overview
//!
//! The first board of the family: the Mono-I, used by the CDI 210/00 and
//! CDI 220/20 class of players. One SCC68070 processor, one MCD212 video
//! decoder and system controller with 1 MB of DRAM in two banks, the CDIC
//! disc interface, the SLAVE microcontroller for input and front panel, an
//! 8 KB battery RAM with a clock, a system ROM, and an expansion connector
//! for the Digital Video Cartridge. Consensus of \[3]\[4]; chip facts from
//! \[1]\[2].
//!
//! Wired by `top-machine-cdi`.
//!
//! ## Memory map
//!
//! | Range | Device | Evidence |
//! |---|---|---|
//! | `0x000000–0x07FFFF` | DRAM bank of plane A, 512 KB | official \[1] |
//! | `0x200000–0x27FFFF` | DRAM bank of plane B, 512 KB | official \[1] |
//! | `0x300000–0x303FFF` | CDIC: sector buffers, then registers from `0x303C00` | write-up \[5], single source |
//! | `0x310000–0x310007` | SLAVE: four byte channels at the odd addresses | write-up \[6], single source |
//! | `0x320000–0x323FFF` | battery RAM and clock: one byte per word, even addresses | reference \[7], single source ([U-4671]) |
//! | `0x400000–0x4FFBFF` | system ROM select; known images are 512 KB, mirroring is [U-4672] | official decode \[1] |
//! | `0x4FFC00–0x4FFFDF` | system I/O, not acknowledged by the MCD212 | official \[1] |
//! | `0x4FFFE0–0x4FFFFF` | MCD212 registers | official \[1] |
//! | `0xD00000–0xEFFFFF` | Digital Video Cartridge expansion, when fitted (see [`dvc`]) | reference \[7], single source ([U-4680]) |
//! | bits 31–30 = `10`, supervisor | SCC68070 on-chip peripherals | official \[2] |
//!
//! Everything else is undriven: an access gets no acknowledge, and a bus
//! error after one line if the MCD212 bus-error timer is enabled.
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset.** The MCD212 steers the first four word reads to the ROM, so
//!    the processor loads its stack pointer and PC from `0x400000` and
//!    `0x400004`. Official \[1].
//! 2. **Clocks.** One crystal feeds the MCD212 and, through it, the
//!    processor's oscillator input: see [`timing`].
//! 3. **Interrupt wiring.** The MCD212 drives `INT1`, the SLAVE `IN2` and the
//!    CDIC `IN4`, whose acknowledge cycle takes the vector from the CDIC.
//!    The cartridge shares `IN4`: the first of the two to ask keeps the line
//!    and answers the acknowledge until it lets go. Reference \[7], single
//!    source ([U-4605]). The machine saves [`board::In4Owner`] because both
//!    sources can be active at a cut. The CDIC wins simultaneous requests
//!    from idle (`choice`, ADR-0054 §4).
//! 4. **Pointing devices.** Two ports speak the serial protocol in
//!    [`pointing`]; the SLAVE receives them, not the processor's UART.
//!    Write-up \[6].
//! 5. **Sectors.** The Mode 2 sector layout and the subheader are in
//!    [`sector`], the disc label, path table and directories in [`label`];
//!    reading and checking sectors is the disc reader's work.
//! 6. **SLAVE.** The channels and messages of the control microcontroller
//!    are in [`slave`], which answers them as the reference does.
//! 7. **Attenuator and mixer.** The Green Book 4-channel stereo attenuator
//!    and ADPCM/CD-DA mixer live in [`audio`].
//!
//! ## Known unknowns
//!
//! - [U-4605]: second source for the interrupt wiring; DMA request lines.
//! - [U-4647]: Mono-I attenuator step quantization, SLAVE `0xC0..=0xCF`
//!   low-nibble mute bits, and hardware mixing saturation order.
//! - [U-4670]: crystal value per board and region.
//! - [U-4671]: second source for the battery RAM address; part per model,
//!   initial contents.
//! - [U-4672]: system ROM mirroring; board of some models. The known images
//!   are in [`firmware`].
//! - [U-4680]..U-4684: Digital Video Cartridge windows, decoders, buffers and
//!   RAM speed, documented in [`dvc`].
//!
//! ## References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §3–4.
//! - \[2] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.12.
//! - \[3] CD-i Emulator site, player types.
//!   <https://www.cdiemu.org/site/cditypes.htm>
//! - \[4] ICDIA, player comparison.
//!   <https://icdia.co.uk/players/comparison.html>
//! - \[5] cdifan, *cdichips*, `ims66490cdic.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/ims66490cdic.md>
//! - \[6] cdifan, *cdichips*, `mc6805slave.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/mc6805slave.md>
//! - \[7] MAME, `src/mame/philips/cdi.cpp:92-113`, `378-434` and `442-478`
//!   at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`. Behaviour read; no
//!   code taken.
//!
//! [U-4605]: ../../../docs/unknowns/U-4605-cdi-interrupt-wiring.md
//! [U-4647]: ../../../docs/unknowns/U-4647-cdi-attenuator-and-mixer.md
//! [U-4670]: ../../../docs/unknowns/U-4670-cdi-crystal-per-board.md
//! [U-4671]: ../../../docs/unknowns/U-4671-cdi-nvram-address.md
//! [U-4672]: ../../../docs/unknowns/U-4672-cdi-system-rom-size.md
//! [U-4680]: ../../../docs/unknowns/U-4680-cdi-dvc-address-map.md

#![no_std]
#![forbid(unsafe_code)]

pub mod audio;
pub mod board;
pub mod dvc;
pub mod firmware;
pub mod label;
pub mod pointing;
pub mod sector;
pub mod slave;
pub mod timing;

#[cfg(test)]
mod disc_tests;
#[cfg(test)]
mod pointing_tests;
#[cfg(test)]
mod tests;
