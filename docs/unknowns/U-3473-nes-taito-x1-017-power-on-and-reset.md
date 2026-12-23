---
system: nes
component: "Mapper `552` (Taito `X1-017`) reset state"
question: "Which values do the `X1-017` registers have at power-on, and which of them does a console reset change?"
impact: low
impact_note: "matters to software that uses a register before it writes it"
filed_from: "[Taito X1-017 specification](../../crates/top-cart/src/nes/tier2/x1_017.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3473 — Taito X1-017 power-on and reset state

- System — `nes`
- Impact — low

## Question

What are the bank registers, the RAM enables, the mirroring bit and the interrupt unit at power-on?
Does the chip detect a console reset, which stops M2, and what does it clear then?

## Why it matters

Software that enables the interrupt or reads RAM before it writes the registers depends on it. The
battery-backed RAM is safe during a reset only if it is locked or the CPU makes no stray writes.

## What the references say

- The [measurements in NESdev forum topic 19724](https://forums.nesdev.org/viewtopic.php?t=19724), post `246571`, report that stopping M2 does not disable any RAM region. `hw-measured`. They
  do not cover the other registers or the power-on values. Posts `246594` to `246625` discuss whether
  pin 56 is part of a reset detector and reach no conclusion.
- The [NESdev wiki page for the X1-017](https://www.nesdev.org/wiki/Taito_X1-017) (revision `24125`) does not state any power-on value.

## How it could be settled

On a console, read the RAM, the banks and the mirroring before the first register write, after a cold
start and after a reset with each register at a known value. Start the interrupt counter, reset the
console, and time the next interrupt.

## Current implementation choice

Power-on clears every register: PRG and CHR banks 0, horizontal mirroring, RAM locked, interrupt off
with the counter at 0. The counter does nothing until the first load. A console reset clears only the
interrupt unit, as on the other boards of this module, and keeps the banks and the RAM enables.
