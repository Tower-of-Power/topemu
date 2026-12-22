---
system: snes
component: "Super FX clock pins and selection"
question: "Which Super FX PCB revisions route a local oscillator, and how do MARIO CHIP 1 and later GSU revisions respond to clock-select writes on NTSC and PAL?"
impact: medium
impact_note: "Correct crystal and divider behavior controls execution and ROM/RAM arbitration independently of console speed."
---
# U-1577 — Super FX clock pins and selection

## Question

Which Super FX PCB revisions route a local oscillator, and how do MARIO CHIP 1
and later GSU revisions respond to clock-select writes on NTSC and PAL?

## Why it matters

Correct crystal and divider behavior controls execution and ROM/RAM
arbitration independently of console speed.

## What the references say

Mesen2 gates execution against the console master and implements two
selectable cadences (single-source baseline). The board surveys report 21 MHz-
class clocks and associate half speed with the original MARIO part. Board-
specific input topology and register effects need matched measurements.

## How it could be settled

Measure clock and response timing on marked MARIO CHIP 1, GSU-1 and GSU-2
carts. Toggle the clock-select bit and compare ROM and RAM transactions.

## Current implementation choice

Use Mesen2 timing as the provisional reference. Record the part and clock
source explicitly in reviewed board profiles.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
