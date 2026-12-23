// SPDX-License-Identifier: MPL-2.0
//! Parallel SRAM/FRAM, backup identification and battery files.
//!
//! ## Used in
//!
//! 32 KiB GM76V256CLLFW10 SRAM (F-Zero) and MB85R256 FRAM (`WarioWare`:
//! Twisted!), plus save routing for parallel Flash and serial EEPROM. \[1]
//!
//! ## Overview
//!
//! SRAM and FRAM are immediately writable byte arrays. Flash and EEPROM
//! share the battery-file interface but have their own bus protocols.
//!
//! ## Register / port map
//!
//! | CPU address | Read | Write |
//! |---|---|---|
//! | 0E000000–0FFFFFFF | Parallel backup byte | Parallel backup byte or command |
//! | Low 15 address bits on 32 KiB SRAM/FRAM | SRAM/FRAM index | SRAM/FRAM index |
//! | Low 16 address bits on Flash | Bank-relative access | See [`super::flash`] |
//!
//! ## Behaviour and quirks
//!
//! 1. **Byte bus (consensus, \[1]\[2]\[3]).** Use one wait-controlled
//!    transfer regardless of CPU access width. Return the original
//!    addressed byte repeated into each lane for a halfword or word read.
//!    For stores, use the original byte address and select the source byte
//!    by address bit 0 (halfword) or bits 1:0 (word). There is one side effect
//!    and no implicit alignment of the backup address. The CPU may impose
//!    alignment/rotation separately. SRAM/FRAM uses the low 15 address bits,
//!    writes take effect immediately, and fresh reference backing is `FFh`.
//!    With no parallel backup or mapped peripheral the NanoBoyAdvance result
//!    is `FFh`. GBATEK recommends byte accesses and reads issued from WRAM.
//! 2. **Identification precedence (TopEmu policy, ADR-0034 D6, \[1]\[4]).**
//!    Apply explicit configuration (including no save), then matching board
//!    catalog metadata, then scan ROM on four-byte boundaries from offset
//!    zero, then settle on no save. The first matching prefix selects the
//!    device. Read only bytes present in the image. Nintendo SDK strings
//!    normally have a three-digit version suffix and zero padding, but prefix
//!    matching needs neither.
//!
//!    | Prefix | Result |
//!    |---|---|
//!    | `SRAM_V` or `SRAM_F_V` | 32 KiB SRAM-compatible |
//!    | `FLASH_V` or `FLASH512_V` | 64 KiB Flash |
//!    | `FLASH1M_V` | 128 KiB Flash |
//!    | `EEPROM_V` | EEPROM with unresolved width |
//!
//!    Catalog records may override the backup type, set EEPROM width,
//!    select ROM mirroring and identify GPIO/sensors independently. Avoid
//!    guessing a sensor from save type. If the scan yields incompatible
//!    types, report competing offsets/types and the first-match decision.
//!    Multiple markers for the same type do not conflict. With no catalog
//!    or marker the board has no save: there is no SRAM fallback. Only the
//!    catalog or explicit configuration sets an EEPROM size. Without one the
//!    EEPROM is unresolved, has no writable backing and is reported as such,
//!    distinct from "no save". File geometry and DMA frame length can
//!    corroborate or contradict but never resize. Report source and any
//!    conflict as loader metadata, with an explicit override available.
//!    NanoBoyAdvance instead provisions SRAM or a provisional 8 KiB EEPROM
//!    \[4]\[5]. The resolver is `top_cart::gba`.
//! 3. **Raw saves (consensus, \[3]\[5]\[6]\[7]).** SRAM/FRAM uses 8000h
//!    bytes in ascending offsets. Flash uses 10000h or 20000h bytes, bank 0
//!    first and bank 1 immediately following. EEPROM uses 200h or 2000h
//!    bytes, with blocks in ascending address order and the first eight
//!    wire bits forming the first byte (first bit is bit 7). NanoBoyAdvance
//!    and mGBA use this EEPROM order. Mesen2 and some legacy saves reverse
//!    the eight bytes within each EEPROM block. Conversion reverses each
//!    group of eight bytes, preserving block order and bit order within
//!    each byte. Both formats have the same size, so require known producer
//!    format or an explicit import choice. The canonical writer emits the
//!    exact device payload with no padding, RTC or protocol state.
//! 4. **Padded saves and RTC (format-specific, \[5]\[6]\[7]\[8]).**
//!    NanoBoyAdvance rounds the file length down to a 64-byte boundary for
//!    accepted SRAM/Flash/EEPROM sizes and accesses only the payload, leaving
//!    a short existing tail intact. mGBA may append 16 bytes at the exact
//!    payload end on RTC boards. Offsets 0–6 of the tail hold the seven RTC
//!    date/time bytes, 7 holds control, and 8–15 hold the last-latch Unix
//!    timestamp in little-endian order. mGBA recognizes 01h as a legacy
//!    `FlashGBX` filler for control. Mesen2 uses a separate `.rtc` file with
//!    date/time, status and two alarm bytes (10 bytes total), followed by an
//!    eight-byte big-endian last-update timestamp. RTC epoch conversion and
//!    any real-time catch-up belong to the session. Larger padded dumps must
//!    be matched to the known device and producer layout before stripping a
//!    tail (U-2663). A 20000h file alone cannot prove 128 KiB Flash. Import
//!    must report a size/order conflict without replacing the input file.
//!    Missing backing bytes in a fresh save are `FFh`, not zero.
//!
//! ## Independent test vectors
//!
//! 1. Store word 44332211h at 0E008002h on 32 KiB SRAM. Offset 2 is 33h,
//!    offsets 1 and 3 remain `FFh`, word read at 0F000002h is 33333333h.
//!    Store halfword 7C21h at 0E000003h and expect byte 7Ch only at offset 3.
//! 2. Marker `FLASH_V123` at 100h and `EEPROM_V456` at 200h give Flash
//!    64 KiB with a conflict. An unaligned `SRAM_V` at 0F1h is ignored.
//!    Override with catalog EEPROM 512 B, then with explicit no save, and
//!    check that explicit/catalog choices win in that order.
//! 3. In an 8192-byte EEPROM file, the block at offset 8 has canonical bytes
//!    01 23 45 67 89 AB CD EF. The reverse-order import of EF CD AB 89 67
//!    45 23 01 at offset 8 gives the same block without touching block 0.
//! 4. Import a 10010h-byte Flash/RTC fixture with control 40h and trailer
//!    timestamp bytes 08 07 06 05 04 03 02 01. Payload length is 10000h and
//!    the timestamp integer is 0102030405060708h. A normal raw export is
//!    exactly 10000h bytes. On a non-RTC board the 16 bytes are just a tail.
//!
//! ## Known unknowns
//!
//! - U-2663 — Arbitrary padding and EEPROM byte order lack self-identifying
//!   metadata. Import with known device/format or report ambiguity.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartbackupids),
//!    `gbatek.htm:3924–4016,4199–4215`.
//! 2. [NanoBoyAdvance], `src/nba/src/bus/bus.cc:161–171,262–271`,
//!    `src/nba/include/nba/rom/rom.hh:199–209` and
//!    `src/nba/src/hw/rom/backup/sram.cc:13–24`.
//! 3. [Mesen2], `Core/GBA/Cart/GbaCart.cpp:76–107,160–181` and
//!    `Core/GBA/Cart/GbaEeprom.h:59–73,114–125` (reversed byte storage).
//! 4. [NanoBoyAdvance], `src/platform/core/src/loader/rom.cc:48–96,170–208`,
//!    and `src/platform/core/src/game_db.cc:15–43,59–98`.
//! 5. [NanoBoyAdvance], `src/nba/include/nba/rom/backup/backup_file.hh:21–64`,
//!    `src/nba/src/hw/rom/backup/{flash.cc:18–33,eeprom.cc:22–43,50–73,100–124}`.
//! 6. [mGBA], `src/platform/qt/SaveConverter.cpp:175–227,670–687` (both EEPROM
//!    byte orders and recognition by file size).
//! 7. [mGBA], `src/gba/savedata.c:140–156,507–581,606–666` and
//!    `include/mgba/internal/gba/savedata.h:90–94`.
//! 8. [Mesen2], `Core/GBA/Cart/GbaRtc.cpp:238–288`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c
