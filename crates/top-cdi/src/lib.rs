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
//! Not wired into a machine yet: this crate is outside the workspace until
//! the family is integrated.
//!
//! ## Memory map
//!
//! | Range | Device | Evidence |
//! |---|---|---|
//! | `0x000000–0x07FFFF` | DRAM bank of plane A, 512 KB | official \[1] |
//! | `0x200000–0x27FFFF` | DRAM bank of plane B, 512 KB | official \[1] |
//! | `0x300000–0x303FFF` | CDIC: sector buffers, then registers from `0x303C00` | write-up \[5], single source |
//! | `0x310000–0x310007` | SLAVE: four byte channels at the odd addresses | write-up \[6], single source |
//! | not decoded here | battery RAM and clock | address not documented ([U-4671]) |
//! | `0x400000–0x4FFBFF` | system ROM select; the size per model is [U-4672] | official decode \[1] |
//! | `0x4FFC00–0x4FFFDF` | system I/O, not acknowledged by the MCD212 | official \[1] |
//! | `0x4FFFE0–0x4FFFFF` | MCD212 registers | official \[1] |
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
//! 3. **Interrupt wiring.** Which device drives which processor interrupt
//!    input (video, disc interface, SLAVE) is not in the chip documents
//!    ([U-4605]). [`board`] decodes addresses only.
//! 4. **Pointing devices.** Two ports speak the serial protocol in
//!    [`pointing`]; the SLAVE receives them, not the processor's UART.
//!    Write-up \[6].
//! 5. **Sectors.** The Mode 2 sector layout and the subheader are in
//!    [`sector`]; reading and checking sectors is the disc reader's work.
//! 6. **SLAVE.** The channels and the documented messages of the control
//!    microcontroller are in [`slave`]; nothing answers them yet.
//!
//! ## Known unknowns
//!
//! - [U-4605]: interrupt and request line wiring.
//! - [U-4670]: crystal value per board and region.
//! - [U-4671]: battery RAM address, part per model, initial contents.
//! - [U-4672]: system ROM size and layout per model.
//!
//! The disc interface, SLAVE messages and the cartridge have reserved
//! numbers in `docs/research/cdi/README.md`; their files arrive with their
//! modules.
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
//!
//! [U-4605]: ../../../docs/unknowns/U-4605-cdi-interrupt-wiring.md
//! [U-4670]: ../../../docs/unknowns/U-4670-cdi-crystal-per-board.md
//! [U-4671]: ../../../docs/unknowns/U-4671-cdi-nvram-address.md
//! [U-4672]: ../../../docs/unknowns/U-4672-cdi-system-rom-size.md

pub mod board;
pub mod pointing;
pub mod sector;
pub mod slave;
pub mod timing;
