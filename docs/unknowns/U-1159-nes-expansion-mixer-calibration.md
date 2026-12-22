---
system: nes
component: "Expansion mixer"
question: "What are absolute calibrated gain, sign and load-dependent attenuation for each audible cartridge on early RF, GPM, AV and Twin machines?"
impact: medium
impact_note: "The relative level and polarity belong to the canonical audio identity. Resistor values alone leave the source/load transfer uncertain."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1159 — Expansion mixing matrix by console and cartridge

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

What are absolute calibrated gain, sign and load-dependent attenuation for each audible cartridge on early RF, GPM, AV and Twin machines?

## Why it matters

The relative level and polarity belong to the canonical audio identity. Resistor values alone leave the source/load transfer uncertain.

## What the references say

See the [Twin AN-500B schematic](https://mail.etim.net.au/nesrgb/installation-famicomtwin/famicom_twin_audio.pdf), [AN-505-BK measurements](https://forums.nesdev.org/viewtopic.php?t=16910), [phase comparison](https://forums.nesdev.org/viewtopic.php?p=248109), and the S-NES-APU and ADR-0029 routing contracts (`crates/top-apu/src/lib.rs:799-820` and `docs/adr/0029-nes-family.md:287-292`).

## How it could be settled

Use a calibrated native pulse and expansion stimuli to capture both sides of each cartridge loop and the output of each named revision.

## Current implementation choice

Bind fixed signed coefficients to mixer revision #749, mute stock NES routing and carry measured board classes as evidence. Keep Twin calibration distinct.
