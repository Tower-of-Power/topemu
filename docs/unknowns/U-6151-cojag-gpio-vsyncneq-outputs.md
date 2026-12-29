---
system: arcade
component: "CoJag Jerry GPIO3 and GPIO4 cabinet I/O"
question: "What drive GPIO3 upper bits (/SER-4-1, COINR4-1) and /VSYNCNEQ, and what outputs connect to GPIO4 on HDD vs ROM boards?"
impact: medium
impact_note: "cabinet bookkeeping, recoil/lamps, and sync polling"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6151 — GPIO3 upper bits, /VSYNCNEQ waveform, and GPIO4 output latch wiring

## Question

On `GPIO3` (`F17000` / `04F17000`), how is bit 7 (`/VSYNCNEQ`) driven relative to TOM's `VS`/`VBB`/`VBE` sync pulse, are upper bits `D23..20` (`/SER-4-1`) and `D19..16` (`COINR4-1`) actually readable on 32-bit reads, and what physical outputs (coin meters, gun recoil solenoids, status LEDs, or ROM bank select) connect to `GPIO4` (`F17800` / `04F17800`) on 68EC020 and R3041 boards?

## Why it matters

GUTS I/O tests inspect service/coin switches and sync polarity, and physical coin meters / gun-recoil outputs (if driven via `GPIO4`) must not be confused with ROM-board bank selection.

## What the references say

M1 1134–1136, 1174–1176, 1291–1314 (`single-source (MAME)`) documents `SYSTEM` as `D23..20 = /SER-4-1`, `D19..16 = COINR4-1`, `D7 = /VSYNCNEQ`, `D6 = /S-TEST`, `D5 = /VOLUMEUP`, `D4 = /VOLUMEDOWN`, `D3..0 = ACTC4-1`, yet maps `GPIO3` as a 16-bit read (`uint16_t(m_system->read())`) with `/VSYNCNEQ` left stubbed (`IPT_CUSTOM`). M1 740–752, 1136, 1176 wires `GPIO4` `latch_w` only on R3041 for bit 0 graphics ROM banking and leaves `GPIO4` commented out on 68EC020.

## How it could be settled

Check the `GPIO3` buffer and `GPIO4` latch outputs in the `A053538` and `A055451` schematics (TM-405 Chapter 5), and log `GPIO3` reads and `GPIO4` writes during GUTS I/O and gun-recoil tests.

## Current implementation choice

No driver yet. Plan derives `/VSYNCNEQ` from TOM's vertical sync state, retains `GPIO4` latched bits with timestamped transitions, and routes bit 0 to graphics ROM banking only on `R3041Rom` boards.
