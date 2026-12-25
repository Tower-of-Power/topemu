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
- **Genesis Plus GX and MAME's T-5740 board** — no boot phase that ends. Byte reads at `$018100–$0181FF` always return the first 32 KiB of the image. PicoDrive repeats the same 32 KiB, so the slice offset 0 is `consensus`; its extent and its end are not. MAME's older board instead changes the first three long reads at `$0015E6`.
- **MAME** — names an M95320: 4 KiB with 32-byte pages. Genesis Plus GX and PicoDrive share one SPI model of 64 KiB with 128-byte pages, which its author calls the largest supported size.
- **Bank registers** — Genesis Plus GX and MAME keep four bits of a selector and start the windows at banks 5, 6 and 7. PicoDrive and MAME's older board start them at 0.
- **Console reset** — PicoDrive does not start the boot phase again, and it initialises the SPI state (`single-source`).
- **BlastEm and ares** — no model of this board.
- **Retail timing** — no trace in the sources read for this review (`unknown`).

## How it could be settled

Record `/TIME` and SPI pins from power-up on a release board, then again after a warm reset. Identify the SPI package. Do not store the ROM image.

## Current implementation choice

`Mapper::PierSolar` is a compatibility profile. The hash of each of the five
releases selects it with the boot slice at image offset 0
(`docs/specs/md/board-profiles.csv`). The model repeats that slice across
the aperture until the third completed byte read in the documented range.
Initial bank selectors are linear and bank selection takes the low four bits.
SPI readback drives D0 on the low lane.
Status writes update the protection field and leave write enable to the
enable/disable commands. A console reset restarts the mapper countdown and
keeps the powered SPI state and array.

Open model questions include the boot overlay's exact extent and bank reset
values and wiring, SPI output drive and status-write gating, and whether
console reset changes the SPI pins. There is no retail trace for these
choices.
