---
system: pce
component: "NEC PAC disc sound"
question: "Does a stationary head output an analog level, and how long is the fade to mute?"
impact: low
impact_note: audible only at rest or during fades
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1684 — NEC PAC disc sound at rest and fade timing

- System — `pce`
- Impact — low
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirks 23–24

## Question

Does the analog track output a level while the head is paused or seeking, and how
long is the I1E fade to mute?

## Why it matters

A held non-zero sample is a DC offset; an instant mute can click.

## What the references say

ares keeps reading the stationary analog pair and mutes at once, while noting a
fade of about half a second. Geargrafx ramps over 0.5 s.

## How it could be settled

Record the line output of a NEC unit while paused and during a fade.

## Current implementation choice

Follow ares, matching the Sega PAC model.
