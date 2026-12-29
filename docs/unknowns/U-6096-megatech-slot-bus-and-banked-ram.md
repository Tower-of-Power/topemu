---
system: arcade
component: "Mega-Tech slot bus arbitration and /M3 switching"
question: "How does Mega-Tech arbitrate BIOS Z80 accesses to 68000 space, decode banked RAM, and sequence /M3 slot switches?"
impact: high
impact_note: "instruction ROM reads, 8-slot switching, and SMS cartridge handoff"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6096 — Mega-Tech BIOS Z80 68K-window arbitration, banked RAM, and /M3 slot switching

## Question

When the Mega-Tech BIOS Z80 accesses its 8 KiB banked window (`$8000–$9FFF`, addressed by the 9-bit shift register at `$6000`) to read cartridge instruction ROMs at `$300000` or reset SMS cartridge mappers, how does the board arbitrate against the 68000 / MD Z80 bus? What is the exact banking and reset behavior of `$3000–$3FFF` (and `$7800–$7FFF`), and what hardware reset sequence occurs when switching between MD and SMS (`/M3`) slots?

## Why it matters

Mega-Tech switches live between up to eight heterogeneous cartridges (some native 68000 Mega Drive, some `/M3` Z80 Master System) under BIOS control. Incorrect bus arbitration, stale RAM across slot switches, or wrong `/M3` reset order corrupts instruction banners or hangs newly selected games.

## What the references say

MAME `megatech.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 420–555, `single-source`) copies the selected slot ROM into the 68000 region on `CXD1095` #1 Port E writes, pulses reset on 68000, MD Z80, YM2612, and main VDP, swaps the MD Z80 address map between MD and SMS, serves `$8000–$9FFF` directly from 68000 space without bus-request stalls, models 8 × 4 KiB banked RAM at `$3000–$3FFF`, and leaves `$7800–$7FFF` commented out with `?`.

## How it could be settled

Trace `/BR`, `/BG`, `/RESET`, `/M3`, and slot-select chip enables across the 8-slot backplane on a Mega-Tech PCB during boot enumeration (scanning all 8 slots) and live game switching between MD and SMS cartridges.

## Current implementation choice

No driver yet. Model 8 × 4 KiB slot-indexed BIOS RAM, `$6000` 9-bit serial banking, and clean 68K/Z80/YM/VDP reset on slot switch, reusing `top-md::pbc` and `top-cart::sms` for `/M3`-asserted slots.
