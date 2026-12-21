// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance Game Pak — ROM, backup chips, GPIO and cartridge mappers.
//!
//! ## Used in
//!
//! Retail GBA Game Paks and compatible cartridge slots. The board may include
//! a backup chip, a GPIO-capable ROM with peripherals, a separate tilt ADC,
//! or a Matrix ROM mapper. The multiboot image uses the cartridge header
//! format with an extension for execution from EWRAM.
//!
//! ## Overview
//!
//! The Game Pak ROM bus transfers 16 bits at a time. WS0, WS1 and WS2 expose
//! the same 25-bit byte offset with independent WAITCNT timing. The parallel
//! backup bus has 8 data lines. The S-3511A RTC runs independently of serial
//! transfers, and EEPROM write completion uses elapsed emulated cycles.
//! The CPU/bus owns access timing, prefetch and CPU alignment, and the cart
//! owns address decoding, device routing and device state. \[1]\[2]\[3]
//!
//! ## Register / port map
//!
//! | CPU range | Port |
//! |---|---|
//! | 08000000–09FFFFFF | WS0 ROM |
//! | 0A000000–0BFFFFFF | WS1 ROM |
//! | 0C000000–0DFFFFFF | WS2 ROM |
//! | 0D000000–0DFFFFFF or 0DFFFF00–0DFFFFFF | WS2 EEPROM, see [eeprom] |
//! | 0E000000–0FFFFFFF | Parallel backup and optional tilt, see [backup] and [sensors] |
//! | 080000C4, 080000C6, 080000C8 | Optional ROM GPIO, see [gpio] |
//! | 08800100–0880010F | Matrix mapper registers on equipped boards, see [`video_pak`] |
//!
//! ## Behaviour and quirks
//!
//! 1. **Header (documented, \[1]).** The standard header occupies offsets
//!    000h–0BFh. Read fixed-width ASCII fields within their bounds. No field
//!    declares save technology. Validate the complement by requiring
//!    `(0x19 + sum(bytes[0xA0..=0xBD])) mod 256 = 0`.
//!
//!    | Offset | Bytes | Field |
//!    |---|---:|---|
//!    | 000 | 4 | ARM entry instruction, normally a branch |
//!    | 004 | 156 | Boot logo field |
//!    | 0A0 | 12 | Game title |
//!    | 0AC | 4 | Game code |
//!    | 0B0 | 2 | Maker code |
//!    | 0B2 | 1 | Fixed 96h |
//!    | 0B3 | 1 | Main unit (00h on GBA) |
//!    | 0B4 | 1 | Device type, normally 00h, bit 7 selects DACS geometry on debug hardware |
//!    | 0B5 | 7 | Reserved, normally zero |
//!    | 0BC | 1 | Software version |
//!    | 0BD | 1 | Header complement |
//!    | 0BE | 2 | Reserved, normally zero |
//!
//! 2. **ROM reads (single-source NanoBoyAdvance, corroborated for the bus
//!    shape by GBATEK, \[1]\[2]\[3]).** The nonsequential halfword access
//!    latches `address & 0x01FF_FFFE` with the board ROM mask applied.
//!    A sequential read consumes the next halfword from the same latch.
//!    A halfword advances it by two bytes under the board mask. At a 128 KiB
//!    CPU address boundary the bus starts a nonsequential access. A word
//!    consists of low then high halfwords. Byte reads select one lane of a
//!    halfword. For an undriven ROM halfword, return the low 16 bits of the
//!    latched byte offset divided by two. This address pattern is cartridge
//!    open bus. The general CPU open-bus latch is a separate bus rule.
//! 3. **Board mirrors and compatibility probes (single-source NanoBoyAdvance
//!    for the mask, documented probes, \[1]\[2]\[4]\[5]).** Default to a
//!    32 MiB address mask. When catalog metadata marks a board as mirroring,
//!    reduce the mask to the next power of two of the actual ROM length minus
//!    one. Preserve the dumped length when checking whether a read is driven.
//!    Classic NES / Famicom Mini software checks cartridge mirrors, lack of
//!    parallel backup on its EEPROM boards and console RAM mirrors. mGBA
//!    maps four copies of 1 MiB ROMs, while the NanoBoyAdvance catalog can
//!    repeat them throughout the window. Keep this board-specific. RAM-mirror,
//!    prefetch, CPU open-bus and untouched RAM probes belong to the system
//!    bus/reset contract. Preserve their actual read results without
//!    title-specific data injection. U-2655 covers unresolved board decode
//!    and power-up data.
//! 4. **Multiboot layout (documented, \[1]).** Load the 192-byte header at
//!    02000000h and the program/data block starting at 020000C0h. The 32-bit
//!    ARM entry at offset C0h is for Normal/Multiplay, and E0h is the Joybus
//!    entry if supported. The BIOS redirects the entry at offset zero.
//!    Byte C4h starts at zero and receives 01h (Joybus), 02h (Normal) or 03h
//!    (Multiplay). Byte C5h starts at zero and receives slave ID 1–3 for
//!    Normal/Multiplay (always 1 in Normal). Joybus leaves C5h alone.
//!    C6h–DFh is unused by this layout. Entry runs in ARM System mode.
//!    The destination is 256 KiB EWRAM, including the header. Transfer and
//!    BIOS handoff are system/SIO responsibilities. C4h here is an EWRAM
//!    byte offset independent of Game Pak GPIO.
//!
//! ## Independent test vectors
//!
//! Use synthetic fixtures, fresh device state between cases, and only the
//! named bus operations. Each device header adds its own numbered vectors.
//!
//! 1. Header of C0h bytes with A0h='A', B2h=96h, BCh=01h and the other
//!    checksum inputs zero has BDh=0Fh. Changing `BCh` to 02h invalidates it.
//!    Changing A0h in a C0h-1-byte image must never trigger an out-of-range read.
//! 2. A cart with bytes 34 12 78 56 at offsets 40h–43h reads 56781234h
//!    from 08000040h, 0A000040h and 0C000040h on separate nonsequential reads.
//! 3. A 1 MiB image with halfword `BEEFh` at offset 4h returns 0002h from
//!    08100004h by default, `BEEFh` with mirroring. With mirroring disabled,
//!    a word at 08100004h is 00030002h and a byte at 08100007h is 00h.
//! 4. With a linear image filled through offset 20001h, put 1234h at 1FFFEh
//!    and `ABCDh` at 20000h. A burst ending at the former and continuing at
//!    the latter re-latches at the 128 KiB boundary and returns `ABCDh`.
//! 5. A synthetic multiboot header with distinct C0h/E0h ARM entry words
//!    uses C0h for Multiplay slave 2 and sets C4h/C5h to 03h/02h. Joybus uses
//!    E0h, sets C4h to 01h and preserves the uploaded C5h byte.
//!
//! ## Known unknowns
//!
//! - U-2655 — Per-board ROM decode beyond the catalog, partially driven last
//!   halfwords in odd-length images, and specific untouched RAM dependencies.
//!   Check each ROM halfword for length and use its address-pattern byte for
//!   a missing lane. Use the existing console reset pattern for untouched RAM.
//! - Device-specific entries are in the submodules.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartridges),
//!    pinned local `gbatek.htm:3709–3918,6151–6164`, SHA-256
//!    `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`.
//! 2. [NanoBoyAdvance], `src/nba/include/nba/rom/rom.hh:27–46,118–218`.
//! 3. [NanoBoyAdvance], `src/nba/src/bus/bus.cc:126–171,233–271`.
//! 4. [NanoBoyAdvance], `src/platform/core/src/loader/rom.cc:48–96` and
//!    `src/platform/core/src/game_db.cc:29–43,73–98` (board metadata).
//! 5. [mGBA], `src/gba/gba.c:425–485` (loading and mirrors).
//!
//! These references are research provenance. Implementation uses these
//! headers and synthetic/oracle tests as its inputs.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

pub mod backup;
pub mod eeprom;
pub mod ereader;
pub mod flash;
pub mod gpio;
pub mod rtc;
pub mod sensors;
pub mod video_pak;
