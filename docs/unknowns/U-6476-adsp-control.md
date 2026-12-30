---
system: arcade
component: "Shared DCS ADSP control space"
question: "Which transfer mechanisms and register aliases are present on the 2115 configuration?"
impact: medium
filed_from: "[DSP](../../crates/top-adsp21xx/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6476 — DCS ADSP control space

## Question

Does any 2115 board use a register-driven byte transfer at DM 3fe0–3fe4?
Which SPORT0 multichannel modes are wired?

## Why it matters

A software-triggered byte transfer would change PM or DM, and a pending
completion could wake an idle DSP. The mono DCS boot stream alone cannot
establish this behaviour for later configurations.

## What the references say

The [Zeus study §6](../research/midway-zeus/README.md#6-dcs-and-dcs2)
(D 349–386,476–524, single-source) distinguishes a 2115 RAM board from
the ROM-based 2104 configuration. It describes a separate boot source.
The [KI study §5](../research/killer-instinct/README.md#5-dcs-sound-computer)
documents the 2105 boot stream. Neither establishes a 2115 BDMA register map.

## How it could be settled

Check the part-specific memory map against the board schematic. Trace
control writes, external byte selects and PM changes on the RAM board
before testing transfer direction, completion and interrupt priority.

## Current implementation choice

Model the boot sequencer independently of SPORT transfers. Retain the
control words in snapshots without initiating a register-driven byte
transfer. Exercise SPORT0 in single-channel mode only.
