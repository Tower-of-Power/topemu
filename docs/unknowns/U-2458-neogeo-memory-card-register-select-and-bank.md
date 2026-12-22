---
system: neogeo
component: "Memory card register select and bank register"
question: "What does the card window return and accept while latch Q4 selects the attribute (register) space, and does the bank register at 380011 reach the card connector..."
impact: low
impact_note: only reachable by software that selects the attribute space or the bank
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2458 — Memory card register select and bank register

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `card.rs` quirks 5 and 6, issue #845, M-NG plan

## Question

What does the card window return and accept while latch Q4 selects the attribute (register) space, and does the bank register at 380011 reach the card connector on each board?

## Why it matters

SNK cards have no attribute memory, but the BIOS may probe it; a third-party card could react differently.

## What the references say

- MAME reads FFFF in register mode and still writes the data array; it drives card address bits 23..21 from 380011 (`mame@7713cf71:src/mame/snk/neogeo.cpp:940-942,1071-1098`; `mame@7713cf71:src/mame/snk/ng_memcard.cpp:95-123`).
- Geolith tracks Q4 without using it and marks 380011 TODO (`Geolith@b165a0df:src/geo_m68k.c:1011-1014,1064-1068,1103-1106`). FBNeo ignores both (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2121-2213`).

## How it could be settled

Read and write the window with Q4 clear on hardware with a NEO-IC8 card and with no card; probe card connector pins A21–A23 while writing 380011.

## Current implementation choice

MAME: register mode reads all ones and writes still land when unlocked; the bank has no visible effect on the 2 KiB card.

Implemented (I-NG-CARD1, #883): latch Q4 (`SystemLatch::card_normal_space`) gates word reads (clear returns `0xFFFF`, set reads card data) and does not block writes; odd-byte writes to `380011` latch the 3-bit bank in `MemoryCard` (cleared on reset) without affecting the 11-bit 2 KiB index.
