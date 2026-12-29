---
system: arcade
component: "Hang-On Jr. analogue I/O"
question: "What ADC chip, resolution, channel mux, polarity, and Z80 ports read Hang-On Jr. steering potentiometer and brake?"
impact: medium
impact_note: "required for playable Hang-On Jr."
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6224 — Hang-On Jr. analogue steering and brake ADC interface

## Question

Which ADC IC (or comparator/mux circuit) reads the handlebar steering potentiometer and brake control on *Hang-On Jr.* (`hangonjr`)? What are its bit resolution, range, centre value, polarity, conversion-trigger/ready handshake, and Z80 I/O port addresses?

## Why it matters

Digital joystick input cannot properly emulate proportional steering and braking without knowing the ADC scaling, deadzone, and port protocol.

## What the references say

- **M** / **N**: identify *Hang-On Jr.* as using analogue handlebar steering and brake controls (`single-source`).
- Exact ADC part number and Z80 read/write timing were not verified during this study (`unknown`).

## How it could be settled

Inspect pinned `segae.cpp` *Hang-On Jr.* machine config and `HANGONJR` manual/schematics.

## Current implementation choice

No driver yet. Plan to reuse/extend the `WHEEL` / `DrivingInputs` typed panel pattern in `top-session/src/arcade/devices.rs:64–92`.
