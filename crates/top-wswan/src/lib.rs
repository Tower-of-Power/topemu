// SPDX-License-Identifier: MPL-2.0
//! Bandai `WonderSwan` family system chips: ASWAN, SPHINX and SPHINX2.
//!
//! # Used in
//!
//! `WonderSwan` (ASWAN, monochrome), `WonderSwan` Color (SPHINX) and
//! `SwanCrystal` (SPHINX2). The Pocket Challenge V2 also carries an ASWAN and is
//! a later, optional variant.
//!
//! # Overview
//!
//! One chip holds the NEC V30MZ processor (crate `top-v30mz`), the video
//! generator, four wave sound channels, two timers, the interrupt controller,
//! the key matrix, the serial port, the internal RAM and, on the colour chips,
//! two DMA units and the Hyper Voice sample channel \[1]. This crate models
//! everything in the chip except the processor, plus the cartridge mapper
//! registers. The cartridge description lives in `top-cart` (ADR-0051 §1).
//!
//! The crystal is 12 288 000 Hz. It is split into four access slots of
//! 3 072 000 Hz: processor, display, sound and, on the colour chips, palette
//! reads. A line is 256 processor clocks, a frame 159 lines, so the frame rate
//! is 4000 / 53 Hz \[2]. `single-source (WSdev)`.
//!
//! # Register / port map
//!
//! Memory, 20-bit physical addresses \[3]:
//!
//! ```text
//! 0x00000-0x0FFFF  internal RAM: 16 KiB on ASWAN, 64 KiB on the colour chips
//! 0x10000-0x1FFFF  cartridge save RAM window (flash on the development board)
//! 0x20000-0x2FFFF  cartridge ROM window 0
//! 0x30000-0x3FFFF  cartridge ROM window 1
//! 0x40000-0xFFFFF  cartridge ROM, linear window
//! 0xFF000-0xFFFFF  boot ROM on ASWAN until locked out
//! 0xFE000-0xFFFFF  boot ROM on the colour chips until locked out
//! ```
//!
//! Ports \[4]. Names of the single ports are in [`map::port`].
//!
//! ```text
//! 0x00-0x1F  display control, scroll, windows, panel, shade table
//! 0x20-0x3F  monochrome palettes
//! 0x40-0x52  general DMA and sound DMA (colour)
//! 0x60-0x6B  system control 2 and 3, Hyper Voice (colour)
//! 0x70-0x77  panel timing (SPHINX2)
//! 0x80-0x9F  sound
//! 0xA0-0xAB  system control, timers
//! 0xB0-0xB7  interrupt controller, serial port, key matrix
//! 0xBA-0xBE  internal EEPROM
//! 0xC0-0xFF  cartridge
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Access slots.** Only the processor slot reaches the cartridge bus, so
//!    both DMA units stop the processor while they run \[2]\[9].
//!    `single-source (WSdev)`.
//! 2. **Interrupt latch.** A source sets its pending bit only while it is
//!    enabled. Disabling it later does not clear the bit. The serial and
//!    cartridge sources are levels and set the bit again right after an
//!    acknowledge while they hold \[5]\[17]. `single-source (WSdev)` with the
//!    latch `test-measured`.
//! 3. **Vector.** The vector number is the base written to port `0xB0`
//!    (bits 7..3) plus the number of the highest pending source \[5].
//!    `single-source (WSdev)`.
//! 4. **Timers.** A reload write also loads the counter. The interrupt comes
//!    when the counter steps from one to zero. With repeat on, the counter
//!    takes the reload value and never reads zero. The enable bit gates the
//!    write-back of the decremented value, not the comparison. A timer held
//!    at one requests its interrupt on **each** blank, even after software
//!    acknowledges it or enables the source late \[6]\[20]\[21]. `consensus`.
//! 5. **Colour gate.** Bit 7 of port `0x60` turns on the colour resources:
//!    the upper 48 KiB of RAM, both DMA units, the palette RAM and the 4-bit
//!    tile formats, which need bits 6 and 5 in that order \[1]\[4].
//!    `single-source (WSdev)`.
//! 6. **Sprite table.** At line 144 the 512-byte sprite table is copied into
//!    the chip, one word per clock; the next frame draws from the copy \[12].
//!    `single-source (WSdev)`. [`video::beam`] has the clocks of the whole
//!    picture.
//! 7. **Sprite limit.** The first 32 sprites in table order whose rows meet
//!    the line are drawn, chosen by Y only; earlier entries end on top \[12].
//!    `single-source (WSdev)`.
//! 8. **Transparency.** With 2-bit tiles, colour 0 is transparent in palettes
//!    4..7 and 12..15 only. With 4-bit tiles it is transparent in every
//!    palette \[11]. `single-source (WSdev)`.
//! 9. **Noise.** The 15-bit shift register takes `NOT (bit 7 XOR tap)` as its
//!    new bit 0, the tap chosen from eight positions \[13]\[17].
//!    `single-source (WSdev)`, sequence lengths `test-measured`.
//! 10. **Open bus.** An unmapped port reads `0x90` on ASWAN and on the colour
//!     chips in monochrome mode \[4], `single-source (WSdev)`, and `0x00` in
//!     colour mode, `single-source (Mesen2)` (U-4376).
//! 11. **Internal EEPROM.** The port interface moves whole 16-bit words. The
//!     protect bit cannot be cleared and blocks writes from word `0x30`
//!     \[15]. `single-source (WSdev)`.
//!
//! # Known unknowns
//!
//! - U-4362: timer test mode of port `0xA3`.
//! - U-4363: when the sprite base, first and count registers are sampled.
//! - U-4364: the line counter write (`0x18`) and non-default frame lengths.
//! - U-4365: levels of the speaker main volume (`0x9E`).
//! - U-4366: power-off through port `0xAC`.
//! - U-4367: the power-up handshake of the Bandai 2003.
//! - U-4368: save RAM size for footer type `0x01`.
//! - U-4369: Hyper Voice scaling in the headphone mix.
//! - U-4370: boot ROM hashes and whether the checksum is verified.
//! - U-4371: the cartridge clock speed bit (`0x60` bit 0).
//! - U-4373: key matrix polarity and the bits of Start, A and B.
//! - U-4375: EEPROM busy time and power-on write-enable state.
//! - U-4378: serial buffer behaviour at the edges.
//! - U-4379: bits of the sound test port.
//! - U-4381: divider and interrupt details of the cartridge clock ([`rtc`]).
//! - U-4382: details of the cartridge flash ([`flash`]).
//! - U-4384: WSdev observations diverging from the S-3511A datasheet ([`rtc`]).
//! - U-4385: receive timing and control changes on the [serial cable](serial::link).
//! - U-4386: first pitch change after writing a nonzero sweep period.
//! - U-4387: KARNAK conversion latency, `0xD7`/`0xD8` readback, timer edges and
//!   physical GPO/Self-Flash pins ([`karnak`]).
//! - U-4388: Pocket Challenge V2 PCB wiring (absent internal EEPROM, pin-strapped
//!   `4000:0010` boot state, and console variant scope).
//!
//! # References
//!
//! 1. `WSdev` wiki, "`SoC`", <https://ws.nesdev.org/wiki/SoC>
//! 2. `WSdev` wiki, "Timing", <https://ws.nesdev.org/wiki/Timing>
//! 3. `WSdev` wiki, "Memory map", <https://ws.nesdev.org/wiki/Memory_map>
//! 4. `WSdev` wiki, "I/O port map", <https://ws.nesdev.org/wiki/I/O_port_map>
//! 5. `WSdev` wiki, "Interrupts", <https://ws.nesdev.org/wiki/Interrupts>
//! 6. `WSdev` wiki, "Timers", <https://ws.nesdev.org/wiki/Timers>
//! 7. `WSdev` wiki, "Display/IO Ports", <https://ws.nesdev.org/wiki/Display/IO_Ports>
//! 8. `WSdev` wiki, "Boot ROM", <https://ws.nesdev.org/wiki/Boot_ROM>
//! 9. `WSdev` wiki, "DMA", <https://ws.nesdev.org/wiki/DMA>
//! 10. `WSdev` wiki, "Display/Tile Data", <https://ws.nesdev.org/wiki/Display/Tile_Data>
//! 11. `WSdev` wiki, "Display/Palette", <https://ws.nesdev.org/wiki/Display/Palette>
//! 12. `WSdev` wiki, "Display/Sprites" and "Display/Screens",
//!     <https://ws.nesdev.org/wiki/Display/Sprites>,
//!     <https://ws.nesdev.org/wiki/Display/Screens>
//! 13. `WSdev` wiki, "Sound", <https://ws.nesdev.org/wiki/Sound>
//! 14. `WSdev` wiki, "Hyper Voice", <https://ws.nesdev.org/wiki/Hyper_Voice>
//! 15. `WSdev` wiki, "EEPROM" and "Internal EEPROM",
//!     <https://ws.nesdev.org/wiki/EEPROM>,
//!     <https://ws.nesdev.org/wiki/Internal_EEPROM>
//! 16. `WSdev` wiki, "Keypad" and "UART", <https://ws.nesdev.org/wiki/Keypad>,
//!     <https://ws.nesdev.org/wiki/UART>
//! 17. `WSHWTest` README (v0.2.2), <https://github.com/FluBBaOfWard/WSHWTest>
//! 18. `WSdev` wiki, "ROM header", "Mapper", "Bandai 2001", "Bandai 2003",
//!     "KARNAK", "Real-Time Clock", <https://ws.nesdev.org/wiki/ROM_header>,
//!     <https://ws.nesdev.org/wiki/Mapper>,
//!     <https://ws.nesdev.org/wiki/Bandai_2001>,
//!     <https://ws.nesdev.org/wiki/Bandai_2003>,
//!     <https://ws.nesdev.org/wiki/KARNAK>,
//!     <https://ws.nesdev.org/wiki/Real-Time_Clock>
//! 19. `WSdev` wiki, "Display/Windows", <https://ws.nesdev.org/wiki/Display/Windows>
//! 20. Fredrik Ahlström, `WSHWTest` v0.2.3, `README.md:18-39`,
//!     <https://github.com/FluBBaOfWard/WSHWTest/blob/41f94fdab20d706b4ed17d3677e84862d45a6b6e/README.md#L18-L39>
//! 21. `ref: Mesen2@b9fa69dd:Core/WS/WsTimer.cpp:11-35,65-73`

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

pub mod cart;
pub mod dma;
pub mod eeprom;
pub mod flash;
pub mod irq;
pub mod karnak;
pub mod keys;
pub mod map;
pub mod model;
pub mod rtc;
pub mod serial;
pub mod sound;
pub mod system;
pub mod timer;
pub mod timing;
pub mod video;

#[cfg(test)]
mod tests;

pub use model::Model;

/// The family machine tag for chunked state files. Provisional: the
/// architecture guardian assigns the final tag at integration.
pub const MACHINE_TAG: [u8; 4] = *b"WSWN";
