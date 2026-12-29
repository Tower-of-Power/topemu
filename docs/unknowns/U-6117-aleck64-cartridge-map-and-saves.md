---
system: arcade
component: "Aleck 64 cartridge bus and save memory"
question: "What are the exact ROM size limits, mirroring rules, and PCB-verified save chip types (EEPROM 4K/16K vs SRAM) for each of the 11 released titles?"
impact: high
impact_note: "required for layer-2 ROM recipes and persistent high-score/settings saves"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6117 — Aleck 64 cartridge map and per-title saves

## Question

What is the maximum ROM capacity and mirroring behaviour on the E92 PI-bus
cartridge slot, and which exact save memory device (none, 4 Kbit EEPROM,
16 Kbit EEPROM, 32 KiB battery SRAM, or motherboard NVRAM) is fitted on each
of the 11 released Aleck 64 titles?

## Why it matters

Like retail N64 cartridges, the ROM header does not declare the save chip type.
`top-arcade/src/romset/aleck64.rs` recipes need exact per-title ROM sizes,
hashes, and save declarations under ADR-0075 §3.

## What the references say

- **MAME and community summaries** (`consensus`) describe Aleck 64 cartridges
  as PI-bus ROM boards (up to 32 MiB typical) with EEPROM or SRAM saves.
- **Flashcart conversion notes** (`single-source`) mention `EEP4K` and standard
  `SRAM` configurations when adapting individual titles to run on retail N64
  flashcarts.
- A complete PCB-verified table covering all 11 titles (and clones such as
  `srmvsa`) was not verified in this research session.

## How it could be settled

Extract factual ROM sizes/hashes from a pinned MAME `aleck64.cpp` revision
under CLEAN-ROOM third-party data rules, and verify fitted save chips from E90
and E92 cartridge PCB photographs.

## Current implementation choice

No driver yet. Plan reuses `top-n64/src/cartridge.rs` (`Slot`, `SaveKind`) and
declares saves explicitly per game recipe once verified.
