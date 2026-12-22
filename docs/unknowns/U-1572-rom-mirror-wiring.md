---
system: snes
component: "LoROM select and irregular mirrors"
question: "How do less common LoROM board revisions qualify lower ROM selects, and how do unusual multi-chip extents fold?"
impact: medium
impact_note: "An electrically unselected window differs from a ROM mirror even when reads coincide on an ordinary cartridge."
---
# U-1572 — LoROM select and irregular mirrors

## Question

How do less common LoROM board revisions qualify lower ROM selects, and how do
unusual multi-chip extents fold?

## Why it matters

An electrically unselected window differs from a ROM mirror even when reads
coincide on an ordinary cartridge.

## What the references say

The Bleakley board survey and ares agree on the SHVC-1A0N lower windows
(consensus). Mesen2 generic LoROM omits them and maps approximated padding in
4 KiB pages (single-source). The surveyed examples do not enumerate all PCB
and ROM-population combinations.

## How it could be settled

Read synthetic signatures around selected and unselected windows on each
board. Probe non-power-of-two and multi-ROM extents with unique markers,
distinguishing open bus with a known bus latch.

## Current implementation choice

Use reviewed named wiring and the documented generic fallback. Require a
reviewed recipe for unusual extents.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
