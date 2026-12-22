---
system: pce
component: "NEC PAC bank reset"
question: "Which events besides power-on clear the player registers?"
impact: low
impact_note: matters after a soft reset
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1686 — What resets the NEC PAC player bank

- System — `pce`
- Impact — low
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirk 2

## Question

Which events besides power-on clear the player registers on the NEC PAC: the
unit's reset button, a console reset or the SCSI reset line?

## Why it matters

A soft reset during playback must leave the player in the state firmware expects.

## What the references say

ares initialises the bank only at power-on.

## How it could be settled

Arm distinctive register values, trigger each event and read them back.

## Current implementation choice

Power-on only.
