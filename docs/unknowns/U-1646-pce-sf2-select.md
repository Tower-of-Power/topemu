---
system: pce
component: "Street Fighter II′ selector strobe"
question: "Does the card decode 00:1FF4–1FFF, and does it latch two or four address bits?"
impact: medium
---
# U-1646 — Street Fighter II′ selector strobe

## Question

Does the card decode 00:1FF4–1FFF, and does it latch two or four address bits?

## Why it matters

Homebrew, mapper diagnostics and debugger writes can exercise addresses outside the four retail selectors.

## What the references say

Mesen2 decodes the final sixteen bytes of page 00, with four address bits and modulo ROM-page count. MAME and the HuC memory map document only 00:1FF0–1FF3. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Write each of the sixteen strobes from a real harness and sample a distinct byte in the switched window after each write. Include writes to equivalent offsets on other pages.

## Current implementation choice

Use Mesen2 four-bit behavior, with bank 0 on reset.
