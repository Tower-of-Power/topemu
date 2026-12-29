---
system: arcade
component: "Vs. DualSystem shared RAM bus"
question: "What is the exact polarity, gate delay, and unowned-side read value of the Master $4016.2 shared 2 KiB RAM multiplexer?"
impact: high
impact_note: "inter-CPU synchronization and memory corruption on Vs. DualSystem"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6166 — Vs. DualSystem shared 2 KiB RAM arbitration and unowned reads

## Question

On `MDS-01..05` Vs. DualSystem boards, when Master writes `$4016` bit 2
(`OUT2`) to transfer ownership of the shared 2 KiB RAM (`$6000–$7FFF`) between
Master and Slave:
1. Does the ownership switch take effect at the `RP2A03` `OUT2` latch boundary
   (get-to-put CPU cycle transition) or immediately on the write strobe?
2. What value does the unowned CPU observe when reading `$6000–$7FFF` (floating
   open bus, pull-up `$FF`, or stale buffer latch), and are writes silently
   dropped without corrupting the RAM cell if a handoff occurs mid-cycle?

## Why it matters

Every Vs. DualSystem title (*Vs. Wrecking Crew*, *Vs. Balloon Fight*, *Vs.
Tennis*, *Vs. Baseball*, *Vs. Mahjong*, *Vs. Raid on Bungeling Bay*) passes
game state across `$6000–$7FFF`. Wrong polarity or mis-timed handoffs deadlock
DualSystem games or cause deterministic desyncs between Master and Slave.

## What the references say

NESdev (`N4`), MAME (`M1`), and Mesen2 (`E1`) agree (`consensus`) that Master
`$4016.2` controls access to the single 2 KiB shared RAM mirrored across
`$6000–$7FFF` and that the Slave cannot override ownership via its own
`$4016.2`. Emulators diverge on unowned readback (`open bus` vs `$FF` vs
`0x00`, `single-source`) and do not model mid-cycle contention during an
unsynchronized handoff.

## How it could be settled

Inspect the `MDS-01..05` shared-RAM bus transceiver schematics (`S1`) and run
a synchronized dual-CPU probe ROM on a Vs. DualSystem PCB that reads
`$6000–$7FFF` from the unowned side after driving distinct open-bus patterns.

## Current implementation choice

No driver yet. Plan applies Master `OUT2` at the Ricoh `RP2A03` get-to-put
latch edge (matching retail `top-nes` `OUT0–OUT2` timing), drops unowned writes,
and returns CPU open bus on unowned reads until hardware-measured.
