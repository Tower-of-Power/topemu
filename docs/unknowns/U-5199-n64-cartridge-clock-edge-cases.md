---
system: n64
component: Cartridge clock
question: "How does the cartridge real-time clock behave on writes while running, invalid BCD fields, write latency, control byte 1 bit 7, and century values above 1?"
impact: low
impact_note: "edge cases of joybus commands 0x06 to 0x08; normal software stops the clock, waits 20 ms, writes valid BCD for 1900 to 2099, and restarts it"
filed_from: "[top-joybus](../../crates/top-joybus/src/clock.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5199 — Cartridge clock edge cases

## What is known

The N64brew wiki, page *Joybus Protocol* (read 2026-12-25), documents joybus
commands `0x06` (info, returning identifier `0x0010` and a status byte),
`0x07` (read 8-byte block plus status byte), and `0x08` (write 8-byte block,
returning status byte), with the block index masked to its low two bits.

- Block 0 holds control registers: byte 0 bit 0 write-protects block 1, byte 0
  bit 1 write-protects block 2, byte 1 bits 1 and 2 stop counting (reflected in
  status bit 7, `0x80`), byte 1 bit 7 is writable with no visible effect, and
  all other bits and bytes read zero.
- Block 1 is 8 bytes of general-purpose battery-backed RAM.
- Block 2 holds packed BCD seconds, minutes, hours (with bit 7 set), day of
  month, weekday (0 = Sunday), month, year (00..99), and century (0 = 1900s,
  1 = 2000s).
- Block 3 is empty/unused.

## What is not known

- Whether writing block 2 while neither stop bit is set updates the clock
  immediately, drops the write, or corrupts the ticking counter. Current code
  applies the write immediately when block 0 byte 0 bit 1 is clear and counts
  it as a guest date write (ADR-0069 K3).
- What happens when invalid BCD nibbles or out-of-range calendar values are
  written to block 2. Current code preserves the raw bytes and stops advancing
  until a valid date in `1970..=2099` is present.
- Whether the chip reports a busy status or ignores commands during the 20 ms
  window recommended by software after writing block 0. Current code commits
  writes immediately with no busy period.
- What block 0 byte 1 bit 7 (`0x80`) controls on silicon. Current code keeps
  its written value without changing clock behaviour.
- Power-on values of blocks 0, 1, and 2 when the battery is fresh or absent.
  Current code starts with control and RAM zeroed and block 2 set from the
  launch `CivilTime` (ADR-0069).
- Whether century values above 1 wrap, increment past 1, or saturate on real
  hardware. Current code clamps dates set by the host or advanced by elapsed
  time to `2099-12-31 23:59:59`.
- What block 3 returns on read (current code returns zeroes and ignores
  writes) and what channel 4 returns for command `0x06` when an EEPROM is
  present without a clock (`Answer::Silent` vs three zero bytes).

## Current code path

`top_joybus::clock::Clock`, wired by `top_n64::cartridge::Slot` and
`top_machine_n64::plugs::Plugs`.

## How to settle

A test program running on a console with a cartridge that carries the clock
chip, probing each case above via joybus commands `0x06` to `0x08`.
