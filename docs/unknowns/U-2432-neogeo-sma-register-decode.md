---
system: neogeo
component: "SMA register decode"
question: "Which bits and lanes does the NEO-SMA bank register decode, what do unlisted indices select, and does the plain P bank latch stay live on SMA boards?"
impact: low
impact_note: "out-of-pattern accesses; MAME: 16-bit data, plain latch live"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2432 — SMA register decode

- System — `neogeo`
- Impact — low
- Source keys and contract — protection.rs quirks 24, 26, 28; S-NG-PROT #843, M-NG epic

## Question

Which data bits and byte lanes does the NEO-SMA bank register decode, what do the offset-table indices beyond the listed entries select, does the plain P bank latch stay active in `$2FFFF0..$2FFFFF` on SMA boards, and is the ID at `$2FE446` mirrored?

## Why it matters

Only out-of-pattern accesses reach these cases. They decide what a debugger write or a corrupted game state does, and whether savestates from other emulators can be matched.

## What the references say

MAME leaves the plain latch live on the other addresses of the range (marked temporary in its source). `FBNeo` and Geolith route all writes to the SMA handler. MAME's offset tables are padded with zero. The ID decode is a single word in all three. Geolith returns the ID bytes swapped on byte reads.

## How it could be settled

A test ROM on an SMA cartridge that writes the plain latch range and the bank register with byte and word writes and reads the windows back.

## Current implementation choice

MAME: the register takes the 16-bit data value of the write, padded indices select offset 0 (`$100000`), plain latch live on the rest of the range, ID at one word, bytes in big-endian order.
