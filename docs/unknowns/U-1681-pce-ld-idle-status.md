---
system: pce
component: "NEC PAC idle status"
question: "What do O04 and O07 read without a running LaserDisc?"
impact: low
impact_note: firmware and games branch on these bytes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1681 — Player status outside a running LaserDisc

- System — `pce`
- Impact — low
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirks 9–10

## Question

What do O04 bits 3–0 read on the NEC PAC with a CD, with no disc or with a
LaserDisc that is not loaded, and what does O07 read while the mechanism is not
running?

## Why it matters

Firmware and games branch on these bytes.

## What the references say

For O04 bits 3–0, the ares NEC code reports the audio/data nibble (C or E) with
no disc, with a LaserDisc in any state and with a loaded CD, and 0 for a CD that
is not loaded. Its note says a CD reads 2, and its Sega code returns 2 for a
loaded CD and 0 with no disc or an unloaded LaserDisc. Geargrafx, derived from
ares, returns 2 for a CD that is not loaded. ares returns the movement fields in
O07 in every state; the Mega LD bridge in this tree returns $20 when not running.

## How it could be settled

Read O04 and O07 on a NEC unit in each mechanism state with no disc, a CD and a
LaserDisc.

## Current implementation choice

O04 nibble: 2 for a loaded CD, 0 for a CD that is not loaded, otherwise C or E
by the track at the head (E with no disc). O07: the movement fields in every
state.
