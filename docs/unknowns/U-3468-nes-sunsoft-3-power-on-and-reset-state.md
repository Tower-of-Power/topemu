---
system: nes
component: "Sunsoft-3 (mapper `67`)"
question: "What do the Sunsoft-3 registers and its IRQ counter hold after power-on, and does a console reset change them?"
impact: low
impact_note: "matters only to software that relies on a register before it writes it"
filed_from: "[Sunsoft-3 specification](../../crates/top-cart/src/nes/tier2/sunsoft3.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3468 — Sunsoft-3 power-on and reset state

- System — `nes`
- Impact — low

## Question

Which values do the bank latches, the mirroring bits, the IRQ counter, its enable latch and the
high/low byte select hold after power-on? Does a console reset leave them alone or clear any of them?

## Why it matters

A game that enables interrupts before it writes `$8000` and `$D800` would see a leftover IRQ after a
reset. A game that writes `$C800` before `$D800` depends on the byte select.

## What the references say

- The [NESdev wiki page for mapper 067](https://www.nesdev.org/wiki/INES_Mapper_067) (revision `23676`)
  does not describe a start-up state.
- A [chip test on the NESdev forums](https://forums.nesdev.org/viewtopic.php?t=19759) reports that PRG
  and CHR banks can still be changed while `M2` is stopped and that nothing is held in reset.
  `hw-measured` for the banks. The test does not mention the IRQ latches at reset.
- The [pinout](https://www.nesdev.org/wiki/Sunsoft_3_pinout) (revision `24294`) shows no reset input.
  The network on pin 1 only delays `M2`.

## How it could be settled

On a retail cartridge, load the counter, enable it, let the IRQ rise without an acknowledge and press
reset. Test code that runs at the reset vector then clears the interrupt mask before it writes any
mapper register. For the byte select, write one byte to `$C800`, reset, write a second byte and measure
the time until the IRQ. For power-on, repeat the measurements after several cold starts.

## Current implementation choice

All latches start at zero, with the byte select at the high byte. A console reset keeps the banks and
the mirroring, and clears the counter, the enable latch, the raised IRQ and the byte select. That is
the shared rule of the tier-2 boards.
