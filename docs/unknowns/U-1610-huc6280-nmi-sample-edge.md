---
system: pce
component: "HuC6280 CPU"
question: "Which NMI edges qualify during final cycles, waits and interrupt entry?"
impact: low
impact_note: "bare-chip designs with NMI wired."
---
# U-1610 — HuC6280 NMI sample edge

## Question

Which falling edges qualify for NMI during the final hardware cycle of an
instruction, interrupt entry, or a stretched bus access?

## Why it matters

The acceptance boundary determines which PC and status byte are pushed if a
bare-chip design uses the NMI pin. Retail PC Engine-family boards lack an NMI
source.

## What the references say

The [HuC6280 specification](../../crates/top-huc6280/src/lib.rs) note 1 gives
falling-edge detection, priority and the vector. The reference board leaves
NMI disconnected, so its ordered trace does not establish edge qualification.

## How it could be settled

Drive NMI on a bare-chip rig while sweeping the edge across a final bus access,
WAIT and the interrupt-entry cycles. Compare the observed stacking and vector
accesses to the instruction boundaries.

## Current implementation choice

Latch an asserted transition at the board clock and effect boundaries. Give a
latched edge priority at ordinary instruction retirement. Keep edges seen
during BRK or interrupt entry pending until the next ordinary retirement.
