---
system: pce
component: "ADPCM timing"
question: "What are the actual DRAM slot clock and half/end rules, when does the decoder fetch a byte, and when does a rate change alter the sample edge?"
impact: high
impact_note: "sample timing, length and IRQ boundaries."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1668: ADPCM arbitration, length boundaries and divider edge

## Question

What are the actual DRAM slot clock and half/end rules, when does the decoder fetch a byte, and when does a rate change alter the sample edge?

## Why it matters

Polling loops, streaming refresh and save-state continuation depend on these boundaries.

## What the references say

Mesen2 simulates 18-master-clock slots, 17-bit length and a 32 kHz source. Mednafen uses fixed access delays, a 16-bit saturating count, a byte latch and a 32.0875 kHz source. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Trace busy bits, ADPCM IRQs and the MSM5205 VCLK while varying scheduled accesses, divider changes and play/stop across $8000 and zero. Write the current byte between its two nibbles.

## Current implementation choice

Use the documented Mesen2 slot, length and accumulator behaviour.
