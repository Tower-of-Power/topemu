---
system: arcade
component: "Vs. DualSystem cross-CPU IRQ and watchdog"
question: "Is the $4016.1 cross-CPU IRQ edge-latched or level-wired, and what exact address and period govern the DualSystem watchdog reset?"
impact: high
impact_note: "inter-CPU interrupts and unexpected hardware resets on Vs. DualSystem"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6167 — Vs. DualSystem cross-CPU IRQ latch and watchdog timer

## Question

On Vs. DualSystem boards (`MDS-01..05`):
1. Does `$4016` bit 1 (`OUT1`) wire directly (level-sensitive, active-low) to
   the peer CPU's `/IRQ` pin, or does it pass through an external flip-flop
   cleared by a specific peer read/write?
2. What is the exact timeout period, reset scope (Master only vs both CPUs and
   PPUs), and pet trigger (e.g., `$4016`/`$4020` write or periodic IRQ) of the
   onboard watchdog timer?

## Why it matters

Cross-CPU IRQ timing controls every DualSystem frame handshake. An incorrect
watchdog trigger or premature timeout resets running games unexpectedly, while
omitting it hides genuine lockups and differs from cabinet hardware behaviour.

## What the references say

NESdev (`N4`) and MAME (`M1`) document `$4016.1` asserting `/IRQ` on the peer
CPU (`consensus`), with `M1` modelling active-low assertion while `OUT1 == 0`
and deassertion when `OUT1 == 1`. Service schematics (`S1`) show a hardware
watchdog timer on DualSystem PCBs, but emulator documentation gives only
approximate periods (~1.2–1.5 s) and does not settle whether coin-counter
writes at `$4020` or another decode line reset the timer (`single-source`).

## How it could be settled

Trace the `OUT1` and watchdog reset nets on the `MDS-01..05` schematics (`S1`)
and measure the watchdog trip delay on a real board by halting one CPU in a
tight loop while observing `/RST` on both `RP2A03` chips.

## Current implementation choice

No driver yet. Plan models `$4016.1` as an active-low level wire to the peer
CPU's `/IRQ` (updated at the `OUT1` latch edge) and tracks watchdog integration
behind a verified schematic trace before enabling automatic resets.
