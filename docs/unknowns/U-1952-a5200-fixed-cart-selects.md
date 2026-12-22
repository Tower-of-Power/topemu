---
system: a5200
component: "5200 fixed-cart lower mirrors"
question: "Which retail type 16, 19 and 20 PCBs actually drive the lower cartridge select, and do any same-size retail PCBs differ?"
impact: low
impact_note: "games run from the upper window"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1952 — 5200 fixed-cart lower mirrors

## Question

Which retail type 16, 19 and 20 PCBs actually drive the lower cartridge select, and do
any same-size retail PCBs differ?

## Why it matters

Raw fixed-cart heuristics and lower-window reads can pick or expose the wrong ROM
mapping.

## What the references say

Atari800 at c85992c (`DOC/cart.txt:347-351,385-398`; `src/cartridge.c:549-560`)
documents upper-window mapping. Altirra 4.40
(`src/Altirra/source/cartridge.cpp:224-247`) and MAME at 83e7f7b
(`src/devices/bus/a800/cart/rom.cpp:154-209`) also drive mirrors in the lower cartridge
window. The A.N.A.L.O.G. #15 connector description documents the two select lines,
without assigning wiring to individual boards.

## How it could be settled

Identify each retail PCB by its dump SHA-1, trace the selects to the ROM enables and
capture bus data while accessing both halves.

## Current implementation choice

Keep the canonical upper mapping and the lower mirror modeled by Altirra. Preserve
two-chip as a different scheme.
