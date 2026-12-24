---
system: nes
component: "Mapper `91` submapper 0"
question: "What does the interrupt counter of mapper `91` do after 64 edges, and which address lines does its outer bank register decode?"
impact: low
impact_note: "matters only to a game that leaves the counter running after a request"
filed_from: "[Small banking chip specification](../../crates/top-cart/src/nes/tier2/small_asics.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3482 — Counter and outer bank of mapper 91

- System — `nes`
- Impact — low

## Question

Does the counter stop after its request, or does it count on and release the interrupt line after 64
more edges? Does a write to `$7007` also acknowledge? Which address lines select the outer bank
register?

## Why it matters

A game that does not stop the counter would get a different number of interrupts.

## What the references say

- The [NESdev wiki page for mapper 91](https://www.nesdev.org/wiki/INES_Mapper_091) (revision `22474`) says that a binary
  counter counts 64 unfiltered rising edges of PPU `A12`. It gives the mask of the outer bank register
  as unknown. `single-source`.

## How it could be settled

On a cartridge, clock PPU `A12` 200 times after a start and record `/IRQ`. Write the outer bank through
`$8000`, `$9000` and `$8100`.

## Current implementation choice

The counter stops at its request, and a start acknowledges. All of `$8000-$9FFF` selects the outer
bank register.
