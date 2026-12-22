---
system: nes
component: "MMC5 board"
question: "Which reset values, upper SRAM-select lines and MMC5A registers are wired on each board, and what do retained low CHR bits expose after a CHR mode change?"
impact: high
impact_note: "The board identity controls open SRAM windows, reset vectors, revision readback and CHR selection for software that switches bank size."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1156 — MMC5 revision, SRAM and CHR latch edges

- System — `nes`
- Impact — high
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which reset values, upper SRAM-select lines and MMC5A registers are wired on each board, and what do retained low CHR bits expose after a CHR mode change?

## Why it matters

The board identity controls open SRAM windows, reset vectors, revision readback and CHR selection for software that switches bank size.

## What the references say

[NESdev MMC5 and pinout](https://www.nesdev.org/wiki/MMC5) give the board and latch matrices. Mesen2 stores an unshifted CHR index and starts in PRG mode 3 (`Core/NES/Mappers/Nintendo/MMC5.h:173-219` and `Core/NES/Mappers/Nintendo/MMC5.h:333-369`). ares has MMC5A control pins and timer (`ares/fc/cartridge/board/hvc-exrom.cpp:548-571`).

## How it could be settled

Probe CHR address pins through all write-mode/read-mode combinations and identify MMC5A chips and memory selects on verified boards.

## Current implementation choice

Use known ExROM geometries and cold PRG defaults. Use mode-aware CHR high bits and the documented provisional fallback for unspecified retained bits. Gate MMC5A features by revision.
