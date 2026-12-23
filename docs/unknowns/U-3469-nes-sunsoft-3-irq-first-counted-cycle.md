---
system: nes
component: "Sunsoft-3 (mapper `67`)"
question: "Which CPU cycle is the first one that the Sunsoft-3 IRQ counter counts after a write to `$C800` or `$D800`?"
impact: low
impact_note: "one CPU cycle in the position of a raster split"
filed_from: "[Sunsoft-3 specification](../../crates/top-cart/src/nes/tier2/sunsoft3.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3469 — First cycle counted by the Sunsoft-3 IRQ counter

- System — `nes`
- Impact — low

## Question

The write to `$D800` that enables the counter takes one CPU cycle. Is that cycle counted, or is the
next one the first? The same question applies to a `$C800` write while the counter runs: does the
cycle of the write also decrease the value that it loads?

## Why it matters

The answer moves the IRQ by one CPU cycle, or three PPU dots on NTSC, for every raster split.

## What the references say

- The [pinout page](https://www.nesdev.org/wiki/Sunsoft_3_pinout) (revision `24294`) says that a rising
  edge of `M2` combined with its delayed copy clocks the counter, and that both must be high to access
  a register.
- In the [forum test](https://forums.nesdev.org/viewtopic.php?t=19759) the tester supposes that the
  registers latch on the falling edge of the same signal. Another post suggests transparent latches.
  Neither was measured. `single-source`.
- The [mapper page](https://www.nesdev.org/wiki/INES_Mapper_067) (revision `23676`) gives the wrap rule
  without the cycle of the write.

## How it could be settled

On a retail cartridge, load a small count, enable it and run a sled of two-cycle instructions with
interrupts allowed. The return address on the stack shows the cycle of the IRQ. Repeat with counts that
differ by one, and with a `$C800` write while the counter runs.

## Current implementation choice

The counter edge of the write cycle comes before the latch, so the next cycle is the first one counted.
A count of `N` then raises the IRQ on the `N + 1`th cycle after the write.
