---
system: a7800
component: "Unconnected POKEY pins on cartridge boards"
question: "Do other boards leave the pot, keyboard and serial pins open, and what do the read registers return?"
impact: low
filed_from: "[S-A78-POKEY wiring specification](../../crates/top-core/src/a7800/sound.rs) (issue #585)"
---
# U-1839 — Unconnected POKEY pins on cartridge boards

- System: `a7800`
- Component: cartridge POKEY
- Impact: **low**

## Question

Do Commando, PAL and modern boards leave the pot, keyboard and serial pins unconnected as the Ballblazer board does, and what do `ALLPOT`, `POTn`, `KBCODE` and `SKSTAT` read with the pins floating?

## Why it matters

Homebrew that uses POKEY detection or reads these registers depends on it.

## What the references say

- The traced board C026461 Rev A wires none of them (period document).
- The Atari7800 MiSTer core at 7bd1fde6a0 routes a host keyboard to the first chip, which is a core feature.

See the [wiring specification](../../crates/top-core/src/a7800/sound.rs).

## How it could be settled

Trace other boards, and dump the read registers from a test ROM on real cartridges.

## Current implementation choice

Keyboard never asserted, pot inputs open, serial input high, no external serial clock.
