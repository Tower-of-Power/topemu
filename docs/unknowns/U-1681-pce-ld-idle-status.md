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

In ares the NEC code reports the audio/data nibble for a CD, although its note
says a CD reads 2 and its Sega code returns 2. ares returns the movement fields
in O07 in every state; the Mega LD bridge in this tree returns $20 when not
running.

## How it could be settled

Read O04 and O07 on a NEC unit in each mechanism state with no disc, a CD and a
LaserDisc.

## Current implementation choice

O04 nibble: 2 for a loaded CD, C or E for a loaded LaserDisc, else 0. O07: the
movement fields in every state.
