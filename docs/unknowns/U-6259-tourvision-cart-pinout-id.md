---
system: arcade
component: "TourVisión 50-pin cartridge connector"
question: "Are all 50 edge-connector pins identical across V4 cartridges and V1-to-V4 adapters?"
impact: medium
impact_note: "cartridge adapter compatibility and Game ID readback"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6259 — 50-pin cartridge connector and Game ID path

## Question

Does every V4 cartridge PCB and V1-to-V4 adapter follow the exact 50-pin `27C080` + `ID0–ID7` pinout (pins 1–8 active level, pull-ups/pull-downs) when read by the motherboard's `74LS244` buffers?

## Why it matters

System11 previously found an incorrect MAME pinout description for the 4×2 Game ID pins; verifying active polarity and open-pin pull state prevents misreading Game IDs or custom HuCard adapters.

## What the references say

MAME `src/mame/pce/tourvis.cpp:101–156` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) and `hash/pce_tourvision.xml:9–13` list pins `01–08` as `ID0–ID7` read through a `74LS244` near each slot, matching System11's correction (`?p=1943`, `?p=2918`) (`consensus` between current MAME and System11 for ID bit ordering). Empty slots return `0xFF` via `0xC000` bits 4–7 and `cart_id_r`.

## How it could be settled

Continuity-test multiple original V4 cartridges (128 KiB through 768 KiB) and a V1-to-V4 adapter against `JP1`–`JP4` on a V4 motherboard, including checking pull-up resistors on `ID0–ID7`.

## Current implementation choice

No driver yet. Plan stores each slot's 8-bit Game ID directly as metadata and returns `0xFF` when a slot is empty.
