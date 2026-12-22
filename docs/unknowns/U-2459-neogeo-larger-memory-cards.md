---
system: neogeo
component: "Larger and 16-bit memory cards"
question: "How do 4 to 16 KiB 8-bit cards and 16-bit cards map into the window, how does each BIOS detect their size, and which BIOS revisions accept them?"
impact: low
impact_note: "third-party cards larger than 2 KiB and 16-bit bookkeeping cards"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2459 — Larger and 16-bit memory cards

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `card.rs` quirk 10, issue #845, M-NG plan

## Question

How do 4 to 16 KiB 8-bit cards and 16-bit cards map into the window, how does each BIOS detect their size, and which BIOS revisions accept them?

## Why it matters

Users own larger third-party cards; the contract covers only the 2 KiB card until the others are qualified.

## What the references say

- MAME's device comment lists 8-bit and 16-bit cards of 2 to 16 KiB as BIOS-supported but MAME loads only 2 KiB images (`mame@7713cf71:src/mame/snk/ng_memcard.cpp:7-20,64-75`).
- FBNeo keeps a 128 KiB buffer with no 4 KiB mirror, offers a 16-bit card option, sizes a saved card from its header and says the BIOS probes the first byte of each 2 KiB block (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:16-24,1354-1386,2537-2560`).
- The wiki lists sizes 2 to 16 KiB in 2 KiB steps and the header size word (single-source).

## How it could be settled

Trace the BIOS card-size probe (oracle) with images of each size; read the card connector wiring of AES and MVS for A11 and up and for the 16-bit data path.

## Current implementation choice

Only the 2 KiB 8-bit card is in the contract.

Implemented (I-NG-CARD1, #883): fixed 2 KiB 8-bit JEIDA card (`MEMCARD_BYTES`, mirrored every 4 KiB through `800000..=BFFFFF`). `CardBoot` refuses any other image length with `BootError::Card`.
