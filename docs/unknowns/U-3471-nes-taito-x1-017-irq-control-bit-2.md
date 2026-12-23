---
system: nes
component: "Mapper `552` (Taito `X1-017`) interrupt"
question: "What does bit 2 of the `X1-017` interrupt control register `$7EFE` select?"
impact: low
impact_note: "no released game uses the interrupt"
filed_from: "[Taito X1-017 specification](../../crates/top-cart/src/nes/tier2/x1_017.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3471 — Taito X1-017 interrupt control bit 2

- System — `nes`
- Impact — low

## Question

Bit 0 of `$7EFE` runs the interrupt counter and bit 1 connects the flag to `/IRQ`. What does bit 2 do?
Does it select another clock source for the counter, and which one?

## Why it matters

No released game uses the interrupt. New software that sets bit 2 would see a different counter.

## What the references say

- The [measurements in NESdev forum topic 19724](https://forums.nesdev.org/viewtopic.php?t=19724), post `246602`, report that bit 2 must have one certain value for the counter to run, or that
  it selects another clock. Toggling `PPU A12`, `PPU /RD` and `PPU A13` did not clock the counter. The
  wording about the value is unclear, but the worked example in the post counts with bit 2 clear.
  `hw-measured` for the example.
- The [NESdev wiki page for the X1-017](https://www.nesdev.org/wiki/Taito_X1-017) (revision `24125`) says that the function is unknown and that counting works only when the bit is 0.
  `single-source`: it cites the post.

## How it could be settled

On a real cartridge, set `$7EFE` to 5 and then toggle each remaining input of the chip, one at a time.
After each one, read `/IRQ` with bit 1 set.

## Current implementation choice

The counter holds its value while bit 2 is set. The bit has no other effect.
