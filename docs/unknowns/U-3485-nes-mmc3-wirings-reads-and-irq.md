---
system: nes
component: "Mappers `12`, `187` and `245`"
question: "What do the protection reads of mappers `12` and `187` return, and can mapper `245` request an interrupt?"
impact: low
impact_note: "decides the language of one game, and matters to a game on the `F003` board that needs scanline interrupts"
filed_from: "[MMC3 wiring specification](../../crates/top-cart/src/nes/tier2/mmc3_wirings.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3485 — Protection reads and interrupt of three MMC3 boards

- System — `nes`
- Impact — low

## Question

1. Which value does bit 0 of `$4132` have on mapper `12`?
2. What do bits 0 to 6 of the read at `$5000-$5FFF` hold on mapper `187`?
3. Does the interrupt counter of the Waixing `F003` board (mapper `245`) get a clock?

## Why it matters

The bit selects the language of a game on mapper `12`. A game on mapper `245` that waits for a scanline
interrupt would hang.

## What the references say

- The [page for mapper 12](https://www.nesdev.org/wiki/INES_Mapper_012) (revision `18954`) says that all known copies return the
  value for Chinese text. It does not give the value. `single-source`.
- The [page for mapper 187](https://www.nesdev.org/wiki/INES_Mapper_187) (revision `23904`) says that the values are unknown and
  that the game needs only bit 7. `single-source`.
- The [page for mapper 245](https://www.nesdev.org/wiki/INES_Mapper_245) (revision `5871`) shows the PPU `A12` input of the
  `MMC3` connected to ground. The page is also in the category of mappers with scanline interrupts.
  `single-source`.

## How it could be settled

Read the addresses on the cartridges. On an `F003` board, trace the `A12` input and run a scanline
interrupt test.

## Current implementation choice

Mapper `12` returns 0. Mapper `187` drives only bit 7. The counter of mapper `245` gets no clock.
