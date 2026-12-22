---
system: nes
component: "PPU I/O latch and OAM retention"
question: "How do I/O latch and OAM retention vary across revisions, and which PPUs retain OAMADDR through reset?"
impact: medium
impact_note: "long delays between I/O reads and extended forced blank can affect visible state"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1112 — PPU I/O latch and OAM retention

- System — `nes`
- Impact — medium
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

How do the lifetime and settled value of each CPU-facing bus bit and OAM row vary across revisions, especially RP2C07 outside the forced-refresh window?

Which PPU revisions retain a nonzero OAMADDR through an asserted PPU reset with rendering disabled?

## Why it matters

Long delays between I/O reads and extended forced blank can affect visible state.

## What the references say

[PPU registers](https://www.nesdev.org/wiki/PPU_registers) reports temperature-dependent I/O latch decay. [PPU OAM](https://www.nesdev.org/wiki/PPU_OAM) documents PAL forced refresh and gives the expected conditions for retained OAM. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:221–259,1132–1163`, `Core/NES/NesPpu.h:35–36`) models per-bit frame ages and an optional row timeout. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/ppu.cpp:83–89`) clears the entire I/O latch at frame wrap.

[PPU power up state](https://www.nesdev.org/wiki/PPU_power_up_state), initial register values table and OAMADDR note 1, reports retention across PPU reset in NTSC measurements and explains that rendering can subsequently change the pointer. The pinned reset paths clear the pointer in both Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:78–108`, specifically line 103) and ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/ppu.cpp:118–134`, `ares/fc/ppu/ppu.hpp:175–186`).

## How it could be settled

Measure delay sweeps using complementary initialized patterns and masked reads at several temperatures. On PAL, run the OAM sweep with rendering off before line 265 as well as over repeated frames.

Preload distinct bytes at OAM address zero and at a nonzero address. Point OAMADDR at the nonzero byte, assert PPU reset with rendering disabled and read $2004 before any code changes OAMADDR. Repeat by revision and reset alignment to distinguish pointer retention from post-reset OAM activity.

## Current implementation choice

Use Mesen2’s deterministic expiry rules for the CPU-facing latch and as the OAM decay baseline. Apply the documented PAL refresh window independently of rendering enable. Clear OAMADDR on PPU reset, following both pinned implementations.
