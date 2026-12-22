---
system: snes
component: "SETA clock revisions"
question: "What are the measured ST011 and ST018 execution clocks relative to their board oscillators, and are there regional variants?"
impact: medium
impact_note: "Mailbox timing and CPU/coprocessor phase matter at exact cuts."
---
# U-1576 — SETA clock revisions

## Question

What are the measured ST011 and ST018 execution clocks relative to their board
oscillators, and are there regional variants?

## Why it matters

Mailbox timing and CPU/coprocessor phase matter at exact cuts.

## What the references say

Mesen2 uses ST011 at 22 MHz and schedules ST018 against console master time
(single-source baseline). ares uses 15 MHz and 21.44 MHz respectively. A
published clock survey attributes a 21.44 MHz oscillator to the ST018 board.

## How it could be settled

Measure oscillator and peripheral strobes on identified PCBs. Use a short
deterministic mailbox exchange to infer effective cycles in NTSC and PAL.

## Current implementation choice

Use the pinned Mesen2 scheduling behavior until the chip spec settles physical
board profiles.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
