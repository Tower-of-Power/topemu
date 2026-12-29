---
system: arcade
component: "Aleck 64 Mahjong control panel"
question: "What Joybus protocol or matrix-scan hardware interface connects the Mahjong panel used by srmvs, hipai, and hipai2 (and is mayjin3 affected)?"
impact: medium
impact_note: "blocks playable controls for 3–4 of the 11 released titles"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6123 — Aleck 64 Mahjong control panel protocol

## Question

How do the dedicated multi-button Japanese Mahjong panels used by *Super Real
Mahjong VS* (`srmvs`), *Hi Pai Paradise* (`hipai`), and *Hi Pai Paradise 2*
(`hipai2`) communicate with the Aleck 64 (custom Joybus device ID/command,
Randnet-like matrix, or dedicated multiplexed I/O register), and which panel
type does *Mayjinsen 3* (`mayjin3`, shogi) use?

## Why it matters

`top-arcade::cabinet::PlayerInput` provides only 4 directions, 6 buttons, and
Start per player. Mahjong titles require 15+ distinct keys plus arcade inputs.

## What the references say

- **MAME `aleck64` set notes and community controller-patch documentation**
  (`consensus`) confirm that `srmvs`, `hipai`, and `hipai2` require Mahjong
  panels rather than standard JAMMA joysticks.
- Community patches exist to adapt Mahjong inputs to standard N64 controllers,
  implying a dedicated panel scan or Joybus mapping inside the games.
- Exact electrical protocol, device IDs, and `mayjin3` panel wiring were not
  verified in this session.

## How it could be settled

Inspect pinned MAME `aleck64.cpp` and `ares` input-device code for `srmvs`,
`hipai`, `hipai2`, and `mayjin3`, and confirm on hardware with a Mahjong harness.

## Current implementation choice

No driver yet. Plan tracks Mahjong panel support as milestone A5, independent
of standard-joystick E92 games.
