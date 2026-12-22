---
system: neogeo
component: "C ROM address wrap"
question: "What does the sprite fetch read for a tile code beyond the loaded C data, and what do sizes that are not powers of two (for example 6 MiB) address?"
impact: low
impact_note: "MAME's mask against the next power of two"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2422 — C ROM address wrap

- System — `neogeo`
- Impact — low
- Source keys and contract — layout.rs quirk 6; S-NG-CART #840, M-NG epic

## Question

What does the sprite fetch read for a tile code beyond the loaded C data, and what do sizes that are not powers of two (for example 6 MiB) address?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME masks the pixel-expanded tile address, which wraps at the next power of two of the C length and reads a zero-filled buffer between the loaded length and that power of two. Geolith takes the tile address modulo the loaded size. They agree for powers of two only. The C chips are mask ROMs on address lines that are partly decoded, so real behaviour depends on the board.

## How it could be settled

A sprite fetched at a tile code above the loaded size on a title with a non-power-of-two C.

## Current implementation choice

MAME's mask against the next power of two.
