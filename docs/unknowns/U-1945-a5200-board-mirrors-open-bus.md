---
system: a5200
component: 5200 board decode and undriven bus
question: "Which mirrors are visible on each 5200 revision? What drives the BIOS-selected lower 2 KiB and what does a CPU read see when no device drives the bus, especially after ANTIC DMA?"
impact: medium
impact_note: "register mirrors work; undriven reads are a guess"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1945 — 5200 board decode and undriven bus

## Question

Which mirrors are visible on each 5200 revision? What drives the BIOS-selected lower 2
KiB and what does a CPU read see when no device drives the bus, especially after ANTIC
DMA?

## Why it matters

Register probes, cartridge windows, diagnostics and timing-sensitive software can
distinguish a driven byte from a retained one.

## What the references say

The 2026-01-02 Altirra Hardware Reference Manual §§13.2–13.4 documents the full GTIA and
POKEY apertures and an unused lower BIOS window. Atari800 at c85992c
(`src/memory.c:197-246`) and MAME at 83e7f7b
(`src/mame/atari/atari400.cpp:684-693,2479-2490`) agree on the apertures, but fill the
lower BIOS window with different constants. Altirra 4.40
(`src/Altirra/source/simulator.cpp:5128-5141,5179-5201,5350-5378`) has narrower register
mirrors and repeats the BIOS; its empty reads use bus hold (`constants.cpp:71-73`,
`memorymanager.cpp:575-579`). These are documented or emulator-derived behaviours.

## How it could be settled

Run a walking-bit read/write mirror probe on each board, sampling data and chip selects
during known preceding bus values, CPU writes, ANTIC fetches and refresh. Compare both
BIOS windows over the same ROM offsets.

## Current implementation choice

Use the full apertures from the primary hardware manual. Mirror the BIOS into the lower
window and retain the last driven CPU bus byte for undriven reads as in Altirra. Record
no decay model until there is timing evidence.
