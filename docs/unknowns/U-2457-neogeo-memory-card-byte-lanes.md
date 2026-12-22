---
system: neogeo
component: "Memory card byte-lane access"
question: "What does a byte read or write at an even or odd address in the card window do on hardware, given that the 8-bit card sits on the low data byte but is enabled b..."
impact: low
impact_note: software that accesses the card with byte instructions
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2457 — Memory card byte-lane access

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/card.rs` quirks 1–3, issue #845, M-NG plan

## Question

What does a byte read or write at an even or odd address in the card window do on hardware, given that the 8-bit card sits on the low data byte but is enabled by /UDS?

## Why it matters

A BIOS or game that uses byte accesses would see card data in some emulators and all ones in others.

## What the references say

- MAME enables the card only for /UDS, returns FF in the high byte, ignores odd-address writes and stores the low lane of even-address and word writes (`mame@7713cf71:src/mame/snk/neogeo.cpp:1071-1098`; `mame@7713cf71:src/mame/snk/ng_memcard.cpp:7-20,95-107`).
- Geolith returns card data on odd-address byte reads and stores byte writes at any address (`Geolith@b165a0df:src/geo_m68k.c:888-896,1137-1142`). FBNeo reads and writes odd bytes of its card buffer (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2537-2560`).
- The neogeodev wiki says card access must be word-sized or upper-byte (single-source).

## How it could be settled

A test ROM that writes a pattern with word writes, reads it back with byte reads at both addresses, and writes with odd-address byte writes, run on an AES or MVS with a NEO-IC8 card.

## Current implementation choice

MAME: byte reads return FF; even-address byte writes and word writes store; odd-address byte writes are ignored.

Implemented (I-NG-CARD1, #883): `MemoryCard::read_word` returns `0xFF00 | byte`, `NeoGeoMachine::read_byte` always returns `CARD_OPEN_BYTE` (`0xFF`, even and odd addresses), and `MemoryCard::write_index` accepts word writes and even-byte writes while ignoring odd-byte writes.
