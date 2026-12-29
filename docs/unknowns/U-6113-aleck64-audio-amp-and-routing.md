---
system: arcade
component: "Aleck 64 audio routing and amplifier"
question: "Which audio DAC and amplifier parts are fitted, and how are stereo RCA outputs summed to JAMMA mono speaker pins?"
impact: low
impact_note: "analog audio levels, mono summing, and mute/volume behaviour"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6113 — Aleck 64 audio DAC, amplifier, and routing

## Question

Which audio DAC and power amplifier ICs are fitted on E90 and E92 boards, how
are the left and right channels summed for the JAMMA mono speaker output, and
does the board provide a software-visible mute or volume control?

## Why it matters

The RCP Audio Interface produces 16-bit stereo PCM with no separate sound chip.
Differences between stereo RCA and mono JAMMA summing affect presentation and
cabinet wiring accuracy.

## What the references say

- **MAME `aleck64.cpp` descriptions** (`single-source`) note stereo RCA line
  outputs alongside amplified mono audio on the JAMMA speaker connector.
- Exact DAC/amp part numbers, gain staging, and high-pass/low-pass filtering
  were not verified in reviewed sources.

## How it could be settled

Inspect E90/E92 PCB audio stages and measure frequency response and channel
summing on both stereo RCA and JAMMA speaker outputs.

## Current implementation choice

No driver yet. Output pre-DAC 16-bit stereo PCM from `top-n64/src/ai.rs`
through the box-averaging converter to 48 kHz.
