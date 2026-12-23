---
system: md
component: "Lock-on"
question: "What does the patch window of a lock-on board read when the patch chip is absent?"
impact: low
impact_note: "only a base-only dump with a second cartridge that enables the patch"
filed_from: "[Lock-on unit](../../crates/top-cart/src/lock_on.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0761 — Lock-on patch window without the patch chip

## Question

The lock-on board has a 2 MiB base ROM and a 256 KiB patch ROM. `$A130F1` D0
selects the patch ROM at `$300000–$3FFFFF`. If the patch ROM is not there, is
that window open while D0 is set, or does the board still pass the cycle to the
cartridge on top?

## Why it matters

The common dump of this cartridge is the base ROM alone. A user can then fit a
second cartridge whose combined game enables the patch. The base game by itself
never reads the window. Retail boards always have the chip, so this is a
question about incomplete media, not about a product.

## What the references say

- Plutiedev, lock-on page: D0 set replaces the upper cartridge with the patch at
  `$300000–$3FFFFF` (`single-source`). It says nothing about a missing chip.
- The sources of the lock-on decode in `crates/top-cart/src/mapper.rs` (10, 16
  and 26) all assume that the chip is present.

[U-0164](U-0164-md-lockon-residue-jcart-lanes.md) covers the empty edge on top
of the board.

## How it could be settled

On a real board, trace the chip select of the upper edge while D0 is set and
`$300000` is read. If it stays inactive, the window is open without the patch
ROM.

## Current implementation choice

Nothing drives the window, and the bus keeps its residue. The upper cartridge
stays deselected, as it is when the chip is fitted. This is not a registered
hack. The host reports the missing chip by its SHA-1.
