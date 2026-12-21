// SPDX-License-Identifier: MPL-2.0
//! Seiko Instruments S-3511A three-wire real-time clock.
//!
//! ## Used in
//!
//! RTC Game Paks including Pokémon Ruby/Sapphire/Emerald, Boktai and Sennen
//! Kazoku. GPIO wiring is described in [`super::gpio`]. \[1]\[2]\[3]
//!
//! ## Overview
//!
//! A battery-backed calendar advances independently of the serial clock.
//! In TopEmu initialize calendar time from a session-supplied epoch/calendar
//! and advance it by emulated time (16,777,216 master cycles per second).
//! The read command snapshots a consistent value for the entire transfer.
//! The Game Pak IRQ signal is separate from the GPIO data lines. \[1]\[2]
//!
//! ## Register / port map
//!
//! GPIO bit 0 is SCK, bit 1 is bidirectional SIO, and bit 2 is active-high
//! CS. The command column is the canonical byte as sent MSB first. Payload
//! bytes always transfer LSB first. \[1]\[2]\[3]
//!
//! | Register index | Write / read command | Bytes | Meaning |
//! |---:|---|---:|---|
//! | 0 | 60 / 61 | 0 | Force reset strobe |
//! | 1 | 62 / 63 | 0 in baseline | Undocumented |
//! | 2 | 64 / 65 | 7 | Year, month, day, weekday, hour, minute, second |
//! | 3 | 66 / 67 | 0 | Force IRQ strobe |
//! | 4 | 68 / 69 | 1 | Control/status |
//! | 5 | 6A / 6B | 0 in baseline | Undocumented |
//! | 6 | 6C / 6D | 3 | Hour, minute, second |
//! | 7 | 6E / 6F | 0 in baseline | Free/undocumented |
//!
//! ## Behaviour and quirks
//!
//! 1. **Framing and edges (single-source NanoBoyAdvance, \[2]\[4]).**
//!    Set SCK/SIO/CS to output (direction 7h). Start with CS low and SCK
//!    high, then assert CS. This starts a new command. Keep CS high through
//!    the packet. Present SIO before each SCK rising edge and clock eight
//!    command bits. Interpreted MSB first, the command is 60h plus twice
//!    the register index plus one for a read. If first bit is captured in
//!    bit 0, the equivalent is low nibble 6h, bits 6:4 register and bit 7
//!    read. NanoBoyAdvance also recognizes a captured upper nibble 6h by
//!    reversing that byte first, including its precedence if both nibbles
//!    are 6h. Example: the ordinary sequence 01101001 is control read;
//!    the first-bit-in-bit-0 representation is 96h. Capture data writes
//!    one bit at a time on SCK rising edges, low bit of each byte first.
//!    For reads release SIO (direction 5h) after the command, then clock
//!    each reply bit and read it while SCK is high. NanoBoyAdvance changes
//!    SIO on SCK rising, mGBA on falling. CS low ends/aborts the packet.
//!    Baseline SIO reads as zero with CS low. Extra clocks after the
//!    payload have no documented useful effect (U-2660).
//! 2. **Control (single-source NanoBoyAdvance, hardware differences in
//!    \[1]\[2]).** Bits 1, 3, 5 and 6 are writable and read back. Bit 1
//!    is associated with IRQ duty/hold and bit 5 has unknown purpose. Bit
//!    3 enables minute IRQ mode on the chip (30-second duty documented).
//!    Bit 6 selects 24-hour mode. Bit 7 is the hardware power-loss flag,
//!    cleared by reading control per GBATEK. Bits 0, 2 and 4 read as zero.
//!    Baseline powers up with 40h set, latches but does not schedule bit 3,
//!    and keeps power-loss zero. Hardware battery short reports 82h.
//! 3. **Date/time and strobes (single-source NanoBoyAdvance, documented
//!    variations, \[1]\[2]\[4]\[5]).** The calendar bytes are packed
//!    BCD, most significant nibble tens, least significant units. Year
//!    00–99 denotes 2000–2099 in host conversion, month 01–12, day 01–31
//!    subject to month/leap year, weekday 00–06 (Sunday zero), minute and
//!    second 00–59. In 24-hour mode NanoBoyAdvance returns 00–23 BCD.
//!    Hardware documentation uses hour bit 7 as PM in 12-hour mode,
//!    while Mesen2 sets it in both modes. NanoBoyAdvance uses hour modulo
//!    12 and folds the afternoon flag into the pre-BCD integer (OR 40h
//!    before BCD conversion). For example 13:xx returns 65h in 12-hour
//!    mode there, versus 81h with the documented bit-7 encoding. Keep
//!    the baseline byte rule for differential comparison.
//!
//!    Force-reset write clears control bits in NanoBoyAdvance and preserves
//!    its clock source. Force-IRQ write raises the Game Pak IRQ once.
//!    Date/time and time writes consume the required bytes with no calendar
//!    effect in NanoBoyAdvance. Mesen2 accepts those writes. Hardware
//!    reset clears date/time to zero except day/month to 01h and may
//!    strobe on either direction. Unsupported-register reads and reads of
//!    write strobes have no stable reference behavior (U-2660). Use no
//!    side effect in the baseline. GBATEK reports `FFh` for unused commands,
//!    suitable as idle high for an unsupported reply while selected.
//!
//! ## Independent test vectors
//!
//! 1. Start at 2024-02-29 Thursday 13:05:09 in 24-hour mode. Send bits
//!    01100101 with CS high, then read 56 bits with SIO released. The bytes
//!    decoded LSB first are 24 02 29 04 13 05 09h. The first eight wire bits
//!    are 00100100. A 6Dh read instead returns 13 05 09h. Advance a second
//!    mid-transfer and require the in-flight response to retain 09h.
//! 2. Write 68h then payload bits 01010100 (2Ah LSB first). Read back with
//!    69h, expecting 2Ah. A time read at 13:05:09 now starts with 65h on
//!    the NBA contract. Write 60h with no payload, and read control as 00h.
//! 3. Send seven command bits, drop CS, then start a full 66h command.
//!    There is exactly one Game Pak IRQ. Idle with CS low yields SIO=0.
//! 4. Starting at 2024-02-29 Thursday 23:59:59, advance 16,777,216 cycles.
//!    Date/time read in 24-hour mode returns 24 03 01 05 00 00 00h.
//!
//! ## Known unknowns
//!
//! - U-2660 — Exact PM flag/mode, write and reset semantics, unused
//!   registers, signal race/windows, and periodic IRQ timing. Use the
//!   defined baseline for observable behavior and emulated time.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartrealtimeclockrtc),
//!    `gbatek.htm:4316–4376`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/gpio/rtc.cc:19–239` and
//!    `src/nba/include/nba/rom/gpio/rtc.hh:30–36,56–66,94–103`.
//! 3. [NanoBoyAdvance], `src/platform/core/src/game_db.cc:20–26,42–43,59–68` (RTC boards).
//! 4. [mGBA], `src/gba/cart/gpio.c:159–327`.
//! 5. [Mesen2], `Core/GBA/Cart/GbaRtc.cpp:78–159,161–235`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c
