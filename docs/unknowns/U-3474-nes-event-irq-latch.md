---
system: nes
component: "Mapper `105` (`NES-EVENT`)"
question: "Does the `NES-EVENT` board latch its timer IRQ, or does the request end when the counter leaves its final value?"
impact: low
impact_note: "matters only if software does not answer the IRQ for more than a minute"
filed_from: "[NES-EVENT board specification](../../crates/top-cart/src/nes/tier2/event.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3474 — NES-EVENT timer request after the final count

- System — `nes`
- Impact — low

## Question

The timer IRQ of mapper `105` starts when counter bit 29 and the bits of the closed DIP switches are
all 1. The counter does not stop there. Does the request stay until software resets the timer, or does
it end when one of those bits becomes 0 again?

## Why it matters

With the switch setting of the official event the bits stay at 1 for 2^27 cycles, about 75 seconds on
an NTSC console. Software that masks the IRQ for longer would see it on a latched board only.

## What the references say

- The [NESdev wiki page](https://www.nesdev.org/wiki/NES-EVENT) (revision `23388`) says that setting
  bit 4 of `$A000` resets the counter and acknowledges the pending IRQ. It does not say whether the
  request can end earlier. `single-source`.
- [Kevin Horton's study](http://kevtris.org/mappers/nes_custom/NES_EVENT.html) lists an 8-input NAND
  gate and a dual flip-flop, and says that the IRQ is fired when the bits are all 1. It uses one
  flip-flop for the PRG lock and does not say what the other one does. `single-source`.

## How it could be settled

Trace the output of the NAND gate on the board, or mask the IRQ on a cartridge until the counter has
passed the final value and then enable it.

## Current implementation choice

The request is latched. It ends when software sets bit 4 of `$A000`, and at reset.
