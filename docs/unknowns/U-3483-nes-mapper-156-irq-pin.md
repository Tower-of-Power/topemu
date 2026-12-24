---
system: nes
component: "Mapper `156`"
question: "What controls the `/IRQ` pin of the Daou `DIS23C01`?"
impact: low
impact_note: "the known games keep the interrupt masked"
filed_from: "[Small banking chip specification](../../crates/top-cart/src/nes/tier2/small_asics.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3483 — Interrupt pin of mapper 156

- System — `nes`
- Impact — low

## Question

The chip holds `/IRQ` low. Is there a register that releases it, or a counter behind it?

## Why it matters

A program that enables the interrupt would run its handler all the time on the cartridge.

## What the references say

- The [NESdev wiki page for mapper 156](https://www.nesdev.org/wiki/INES_Mapper_156) (revision `24772`) reports the pin as
  always low and its control as unknown. `single-source`.

## How it could be settled

On a cartridge, write every register from `$C000` to `$C01F` and watch the pin.

## Current implementation choice

The pin is not modelled: the board never requests an interrupt.
