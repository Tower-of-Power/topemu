---
system: snes
component: "BS-X MCC memory holes and overlay transitions"
question: "Which addresses does each PSRAM and memory-hole selector decode, and which previous windows remain visible after changing mode or enable?"
impact: medium
impact_note: "A wrong overlay changes the device that receives a read or a write during menu handoff and may affect the pack instead of PSRAM."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3046 — BS-X MCC memory holes and overlay transitions

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

Which addresses does each PSRAM and memory-hole selector decode, and which previous windows remain visible after changing mode or enable?

## Why it matters

A wrong overlay changes the device that receives a read or a write during menu handoff and may affect the pack instead of PSRAM.

## What the references say

Mesen2 [2] overlays BIOS, PSRAM and open bus onto the pack mapping. ares and bsnes [3][4] compute a similar priority with differences in the LoROM hole's upper half and aliases. The Mesen2 map update has no explicit removal for old HiROM $6000–$7FFF PSRAM windows. Fullsnes and BS-X MMIO [6][7] give further board evidence, with the transition matrix still unknown.

## How it could be settled

Boot a project-authored bus probe. Store unique bytes in pack, PSRAM and SRAM, sweep the MCC settings in both bank groups, then repeat after mapping transitions and soft reset.

## Current implementation choice

Use the selected map and priority in notes 3–4. Keep edge aliases and stale windows out of hardware claims.
