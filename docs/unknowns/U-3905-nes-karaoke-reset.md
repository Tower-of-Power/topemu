---
system: nes
component: "Bandai Karaoke Studio (mapper 188)"
question: "Which M60001-0115P outputs are defined at power-on and which survive a console reset?"
impact: low
impact_note: "Reads before the first banking write and reset with a cassette selected"
filed_from: "[Karaoke Studio specification](../../crates/top-cart/src/nes/tier2/karaoke.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3905 — Karaoke Studio startup and reset

## Question

Do the bank, chip select, CIRAM and spare output latches start at repeatable
levels? Does pressing reset change them?

## Why it matters

The vectors always come from the base unit, but an early read below $C000
could see the base unit, an expansion cassette or an undriven data bus.

## What the references say

The [board specification](../../crates/top-cart/src/nes/tier2/karaoke.rs)
lists the sources. Mesen2 [4] begins with internal bank zero (single-source).
The three catalogue entries [3] specify horizontal mirroring. The pinout [2]
identifies no reset input, but pin 19 is unidentified and the register
description [1] gives no power-on values.

## How it could be settled

Probe both PRG enables, the bank lines, pin 24 and CIRAM A10 before the
first write across repeated cold starts. Repeat after selecting an expansion
bank and pressing console reset. Toggle PPU A10 and A11 independently.

## Current implementation choice

Start with $30 in the latch and retain it across console reset.
