---
system: snes
component: "S-RTC register aliases"
question: "Which addresses inside SHVC-LJ3R-01 $2800–2FFF alias each of the S-RTC ports?"
impact: medium
impact_note: "A device override over the entire aperture could hide other bus responses and misroute accesses."
---
# U-1573 — S-RTC register aliases

## Question

Which addresses inside SHVC-LJ3R-01 $2800–2FFF alias each of the S-RTC ports?

## Why it matters

A device override over the entire aperture could hide other bus responses and
misroute accesses.

## What the references say

Bleakley records $2800–2FFF as the S-RTC board aperture and $80–BF:$6000–7FFF
as SRAM (single-source survey). The generic ares Sharp RTC board lists
$2800/$2801 for the ports (single-source emulator model). Neither specifies
measured aliases on LJ3R.

## How it could be settled

Capture address and enable lines during controlled reads and writes to
$2800/$2801 and power-of-two offsets across the aperture.

## Current implementation choice

The plain board cut excludes the clock device. The chip cut starts with the
documented port pair and the evidenced SRAM window.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
