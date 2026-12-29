---
system: arcade
component: "System E rotary dial"
question: "How is the NEC µPD4701AC quadrature counter wired for Riddle of Pythagoras and Megumi Rescue?"
impact: medium
impact_note: "required for playable Riddle of Pythagoras and Megumi Rescue"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6225 — NEC µPD4701AC dial/spinner interface

## Question

On *Riddle of Pythagoras* (`ridleofp`) and *Megumi Rescue* (`megumi`), how is the **NEC µPD4701AC** quadrature decoder/counter wired to the Z80 bus (chip-select port addresses, `/RESET` / latch strobe, counter width, byte-order / high-low readback, X/Y channel routing, button mux, and counts per revolution / polarity)?

## Why it matters

Both games rely on continuous optical spinner/dial motion rather than a digital joystick; wrong counter width, wrap, or reset strobe breaks paddle movement.

## What the references say

- **N** (Nicole Express): reports *Riddle of Pythagoras* and *Megumi Rescue* use an NEC `D4701AC` (`µPD4701AC`) quadrature encoder counter IC (`single-source`).
- Pin-level Z80 decoding and datasheet-vs-board wiring details were not inspected during this study (`unknown`).

## How it could be settled

Inspect the NEC µPD4701 datasheet alongside pinned `mamedev/mame` `src/devices/machine/upd4701.cpp` and `src/mame/sega/segae.cpp`.

## Current implementation choice

No driver yet. Plan a new rotary/dial `PortDevice` descriptor in `top-session/src/arcade/devices.rs` when implementing M6.
