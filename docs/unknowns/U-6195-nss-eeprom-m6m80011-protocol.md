---
system: arcade
component: "NSS M6M80011AP serial EEPROM"
question: "How does the NSS M6M80011AP 64x16 serial EEPROM handle RDY/BUSY timing, command $95 status output and persistence?"
impact: medium
impact_note: "Controls coinage, per-game price/time limits, freeplay and music settings across power cycles."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6195 — NSS M6M80011AP serial EEPROM

## Question

What are the exact `RDY/BUSY` duration, command `95h` status-output bit
stream (busy, write-enable, ECC flags), address range (64×16-bit = 128 bytes)
and write-enable/reset behaviour of the Mitsubishi `M6M80011AP` on
`NSS-01-CPU`?

## Why it matters

MAME `nss.cpp` lists `"EEPROM doesn't save?"` as its first `TODO`, and the
BIOS verifies both a primary block (`00h–3Fh`) and backup copy (`40h–7Fh`)
checksum at boot.

## What the references say

- `consensus` on geometry (64×16-bit = 128 bytes), pinout (`1=/CS, 2=/CLK,
  3=DI, 4=DO, 5=GND, 6=RESET, 7=RDY, 8=VCC`), and opcodes `C5h/05h/25h/15h/95h`
  LSB-first (MAME `nss.cpp:78`, `m6m80011ap.cpp:124–226`;
  `fullsnes.htm:23314–23344`).
- `single-source` (MAME `m6m80011ap.cpp:79–90,104–107,212–223`): discrepancy —
  reads/writes `0x100` bytes (double the 64×16-bit array), hardcodes
  `ready_line()` to `1`, and leaves command `95h` as a log-only stub without
  shifting status bits out.
- `single-source` (`fullsnes.htm:23219–23238`): notes `E000h.W` (EEPROM) and
  `Exxxh.W` (RP5H01) may mirror each other, sharing bits 4, 3 and 0.

## How it could be settled

Capture `A000h.R` and `E000h.W` traces during NSS configuration save and boot
checksum, and exercise `95h` modes 0/1/2 plus write-cycle busy timing on a
standalone `M6M80011AP` IC (or official Mitsubishi datasheet).

## Current implementation choice

No NSS driver yet. Size persisted storage to the datasheet 128 bytes (64×16),
model command `95h` status output per `fullsnes.htm`, and verify `/CS`
interaction with `RP5H01` decoding before freezing persistence.
