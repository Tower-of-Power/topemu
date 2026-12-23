---
system: md
component: "Cartridge serial EEPROM"
question: "Which EEPROM part and straps are on each disputed board, and what does reset do to an in-progress write?"
impact: medium
impact_note: wrong part or pin map loses the save
---
# U-0162 — EEPROM part, address straps and reset during a write

- System: `md`
- Component: Cartridge serial EEPROM
- Impact: **medium** — wrong part or pin map loses the save or clocks the wrong line
- Source keys: Xicor X24C01/02 data book and Microchip AT24C and 24C65 sheets (`official` for those parts); Genesis-Plus-GX `eeprom_i2c.c` and jgenesis `external.rs` (`single-source`).

## Question

Which EEPROM manufacturer, part and address straps are fitted on each disputed board, which address lines and strobes qualify the device, and what does a console reset do to an in-progress write?

## Why it matters

The 1991 header marks a serial device but does not name the part or the SDA/SCL pins. Genesis Plus GX and jgenesis disagree on NBA Jam TE (24C04 versus 24C02), College Slam and Frank Thomas (24C65 versus a 24C64-family part) and Micro Machines 2 (24C16 versus 24C08). jgenesis word writes pass only the low 8 bits at the even address, so they do not update an odd-byte line and do not implement the Acclaim D0 ROM/EEPROM mux. Datasheets program on STOP. The emulator model can store bytes on ACK. A reset in the middle of a page is unmeasured.

## What the references say

- **Datasheets I3–I5** — protocol, page size and write-cycle bounds for the named parts (`official`). They do not describe Mega Drive pin wiring.
- **Genesis Plus GX** — per-family SDA/SCL bit positions and address ranges, and a live update during reception (`single-source`).
- **jgenesis** — different part names on the disputed titles, and `write_word` forwards `value` truncated to 8 bits at the even address (`single-source`).

## How it could be settled

Read the package marking, trace `/CE`, SDA and SCL, and walk address mirrors. Time ACK polling in master clocks. Reset the console at each serial phase and read the array back.

## Current implementation choice

The current choice is implemented in `crates/top-cart/src/eeprom.rs`.

Where the sources dispute a part, the loader uses the one that BlastEm, Genesis
Plus GX and ares agree on: 24C65 for *College Slam*, 24C08 for *Brian Lara
Cricket* (1995) and 24C16 with a J-Cart for *Micro Machines 2*. The RetroShock
PCB list contradicts the first and the last, so a board inspection is still
needed.
