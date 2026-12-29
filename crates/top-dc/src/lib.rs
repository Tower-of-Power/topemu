// SPDX-License-Identifier: MPL-2.0
//! # Sega Dreamcast board
//!
//! Part of the Dreamcast plan (`docs/research/dc/plan.md`). The address
//! decode, the clocks, the flash ROM, the connection between the graphics
//! chip and the renderer ([`graphics`]), and the sound chip with its processor
//! ([`sound`]) exist. [`board`] joins them with the drive and the DMA channels
//! and answers the processor's bus. `top-machine-dc` runs it.
//!
//! ## Overview
//!
//! The board carries an SH-4 processor (Hitachi SH7091), the Holly system
//! chip (graphics core, tile accelerator, system bus logic), the AICA sound
//! chip with its own ARM processor, 16 MiB of main memory, 8 MiB of texture
//! memory, 2 MiB of sound memory, a 2 MiB boot ROM, a 128 KiB flash ROM, a
//! GD-ROM drive, four Maple ports, a serial connector, an expansion
//! connector for the modem or a network adapter, and one video connector
//! whose cable selects the output mode. Official \[1], consensus \[2]\[3].
//!
//! ## Address decode
//!
//! The SH-4 divides its 29-bit physical space into eight areas of 64 MiB.
//! All endpoints are inclusive. Official \[1], table 2-1.
//!
//! | Range | Decode |
//! |---|---|
//! | `0000_0000..=001F_FFFF` | Boot ROM, 2 MiB |
//! | `0020_0000..=0021_FFFF` | Flash ROM, 128 KiB |
//! | `005F_6800..=005F_69FF` | System bus registers (DMA, interrupts) |
//! | `005F_6C00..=005F_6CFF` | Maple registers |
//! | `005F_7000..=005F_70FF` | GD-ROM drive registers |
//! | `005F_7400..=005F_74FF` | G1 bus control |
//! | `005F_7800..=005F_78FF` | G2 bus control |
//! | `005F_7C00..=005F_7CFF` | Graphics DMA control |
//! | `005F_8000..=005F_9FFF` | Graphics core and tile accelerator registers |
//! | `0060_0000..=0060_07FF` | Modem (expansion connector) |
//! | `0070_0000..=0070_7FFF` | AICA registers |
//! | `0071_0000..=0071_000B` | AICA real-time clock |
//! | `0080_0000..=009F_FFFF` | AICA sound memory, 2 MiB |
//! | `0100_0000..=01FF_FFFF` | Expansion devices on the G2 bus |
//! | `0400_0000..=047F_FFFF` | Texture memory, 64-bit access path |
//! | `0500_0000..=057F_FFFF` | Texture memory, 32-bit access path |
//! | `0C00_0000..=0FFF_FFFF` | Main memory, 16 MiB, four images |
//! | `1000_0000..=107F_FFFF` | Tile accelerator parameter input |
//! | `1080_0000..=10FF_FFFF` | Tile accelerator YUV converter input |
//! | `1100_0000..=11FF_FFFF` | Tile accelerator direct texture input |
//! | `1400_0000..=17FF_FFFF` | Expansion devices on the G2 bus (area 5) |
//! | `1C00_0000..=1FFF_FFFF` | Processor internal (area 7): not on the board |
//!
//! ## Quirks
//!
//! 1. Area 0 repeats at `0200_0000`, area 1 at `0600_0000` and area 4 at
//!    `1200_0000`. The boot and flash ROM have no image: the range
//!    `0200_0000..=023F_FFFF` is unused. Official \[1], notes of table 2-1.
//!    Table 2-3 of the same document lists images of both ROMs as cacheable;
//!    the explicit note is followed (U-5283).
//! 2. The texture memory is one 8 MiB memory seen through two address
//!    orders: the 64-bit path interleaves two 4 MiB halves word by word,
//!    the 32-bit path shows them one after the other. Official \[1].
//!    The conversion lives with the texture formats in the
//!    system chip crate; this crate only routes the two ranges.
//! 3. The video cable and the broadcast standard are not registers of the
//!    board: the program reads pins of the processor's general port. Official
//!    \[1] §6.1. See [`profile`].
//! 4. The AICA's battery-backed seconds counter keeps console time.
//!    Software must stop the SH-4 RTC. Official \[1] §§2.2.3, 4.2.3.
//! 5. The flash ROM holds the console's region; the boot ROM is the same
//!    image for every region of a revision. Consensus \[3].
//! 6. The flash ROM part has 256 KiB, of which the console sees the upper
//!    128 KiB. That is why the memory page of \[2] says 256K. See [`flash`].
//!
//! ## Known unknowns
//!
//! - U-5280: the exact ratio from the 13.5 MHz crystal to the processor
//!   clock input.
//! - U-5281: the boot ROM revisions that [`firmware`] does not list.
//! - U-5282: the factory partition fields of the flash ROM beyond region,
//!   language and broadcast standard.
//! - U-5284: the device code of the flash ROM and its undefined status bits.
//! - U-5250, U-5253, U-5259: the time and some details of the sound chip.
//! - U-5285: the general port pins without a description.
//! - U-5283: the extent of the area images and what unmapped addresses
//!   return.
//! - U-5286: accesses of a size that the target does not support.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
//!    chapters 2 (mapping and SH-4 setup), 3 (sync generator), 4 (AICA),
//!    6 (video output) and 8 (registers).
//! 2. Marcus Comstedt, "Dreamcast Programming", <https://mc.pp.se/dc/>:
//!    memory map.
//! 3. Sega Retro, "Sega Dreamcast/Technical specifications" and
//!    "Sega Dreamcast/Hardware revisions".
//! 4. `KallistiOS`, the homebrew system library: video modes and cable
//!    sensing (`hardware/video.c`), flash ROM (`hardware/flashrom.c`), start
//!    of the sound processor (`sound/arm/crt0.s`).
//!    <https://github.com/KallistiOS/KallistiOS>
//! 5. Hitachi / Renesas, *SH7750 Series Hardware Manual*, section 13 (bus
//!    state controller: areas) and section 10 (clock oscillation circuits).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod board;
pub mod expansion;
pub mod firmware;
pub mod flash;
pub mod flash_image;
pub mod graphics;
pub mod map;
pub mod profile;
pub mod serial;
pub mod sound;
pub mod sound_play;
pub mod timing;
pub mod traffic;

pub use board::{Board, Memories};
pub use expansion::{
    BroadbandAdapter, BroadbandState, EmptyExpansion, ExpansionKind, G2Expansion, ModemKind,
    ModemSlot, ModemState,
};
pub use map::{Target, decode};
pub use profile::{Broadcast, Cable, ConsoleProfile, ConsoleRegion, Language};
pub use serial::{
    BufferSerial, EmptySerial, LoopbackSerial, SerialByte, SerialEndpoint, SerialErrors,
    SerialLines,
};
pub use sound::Sound;
pub use timing::VideoMode;
