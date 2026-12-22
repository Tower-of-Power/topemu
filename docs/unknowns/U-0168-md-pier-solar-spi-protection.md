---
system: md
component: "Pier Solar cartridge"
question: "Which SPI part is fitted, and what is the retail protection handshake?"
impact: medium
impact_note: one title, save and boot both unmeasured
---
# U-0168 — Pier Solar SPI part and protection handshake

- System: `md`
- Component: Pier Solar cartridge
- Impact: **medium** — one title, but the save and the boot unlock are both unmeasured
- Source keys: PicoDrive@91a378c `carthw.c` Pier Solar mapper and `eeprom_spi.c` (`single-source`).

## Question

Which SPI EEPROM is fitted, what are its chip-select and write-cycle timings, and what is the cold and warm protection handshake on a release board?

## Why it matters

PicoDrive's model is the only behaviour in the spec: `$A13001` reset value 1, D1 enables three 512 KiB windows, SPI at `$A13009`/`$A1300B`, and a boot path that opens the ROM after three reads. The author describes that countdown as a substitute for a longer sequence. The spec already says so. No retail trace was found.

## What the references say

- **PicoDrive** — the register map and SPI phase above, plus a 16-bit address, 64 KiB array and 128-byte page in the reviewed compatibility device (`single-source`).
- **Retail timing** — no trace in the sources read for this review (`unknown`).

## How it could be settled

Record `/TIME` and SPI pins from power-up on a release board, then again after a warm reset. Identify the SPI package. Do not store the ROM image.

## Current implementation choice

`Mapper::PierSolar` is an explicit P5/P6 compatibility profile. The caller
supplies the boot slice's image offset. The model repeats that slice across
the aperture until the third completed byte read in the documented range.
Initial bank selectors are linear and bank selection takes the full low byte
before applying board address wiring. SPI readback drives D0 on the low lane.
Status writes update the protection field and leave write enable to the
enable/disable commands. A console reset restarts the mapper countdown and
keeps the powered SPI state and array.

Open model questions include the boot overlay's exact extent and bank reset
values and wiring, SPI output drive and status-write gating, and whether
console reset changes the SPI pins. There is no retail trace for these
choices.
