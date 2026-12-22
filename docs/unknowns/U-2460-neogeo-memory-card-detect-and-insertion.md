---
system: neogeo
component: "Memory card detect, write-protect and hot insertion"
question: "In what order do CD1 and CD2 change during insertion and removal, what does the write-protect bit read with no card, does the card itself refuse writes when its..."
impact: low
impact_note: card insertion and ejection while the machine runs
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2460 — Memory card detect, write-protect and hot insertion

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `card.rs` quirks 7–9, issue #845, M-NG plan

## Question

In what order do CD1 and CD2 change during insertion and removal, what does the write-protect bit read with no card, does the card itself refuse writes when its switch is set, and what happens to an access in progress during ejection?

## Why it matters

Insertion and ejection are timestamped input events (plan D8); the BIOS card routines react to the detect bits.

## What the references say

- MAME reports both detect bits and never reports write protection; with no card all three bits read 1; cards load without a reset (`mame@7713cf71:src/mame/snk/neogeo.cpp:1063-1068`; `mame@7713cf71:src/mame/snk/ng_memcard.h:23`).
- Geolith reports write protection but still writes; with no card bit 6 stays 0 (`Geolith@b165a0df:libretro/libretro.c:330-345`).
- FBNeo reports write protection and blocks writes; with no card all three bits read 1; its comment names bit 5 READY rather than CD2 (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:4849-4858`).

## How it could be settled

Scope CD1, CD2 and WP on the AES card connector during slow insertion and removal, with the card switch in both positions.

## Current implementation choice

Both detect bits change together at the input instant; no card reads all three bits as 1; a protected card reports bit 6 = 1 and ignores writes (FBNeo).

Implemented (I-NG-CARD1, #883): `Input::CardInserted` and `Input::CardWriteProtect` apply at step 1 of the tie instant on both AES and MVS; status B (`380000`) bits 6..4 report `0x70` when absent, `0x40` when inserted and write-protected, and `0x00` when inserted and writable; write-protect blocks writes (`single-source (FBNeo)`); ejecting preserves the 2 KiB buffer so reinsertion keeps its bytes; a warm reset preserves presence, switch and bytes.
