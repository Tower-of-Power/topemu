---
system: arcade
component: "System E audio mixing"
question: "Are the two 315-5124 PSG SOUND pins summed mono or stereo, and what relative gain and analogue filter sit before the cabinet amp?"
impact: medium
impact_note: "PSG balance, clipping headroom, and filtering"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6219 — Dual SN76489 analogue summing, gain balance, and filtering

## Question

How does Sega System E combine the two 315-5124 `SOUND` outputs: mono resistive sum or stereo L/R? Are Front and Back PSGs mixed at equal gain or weighted differently, and what DC-blocking / low-pass filtering precedes the cabinet power amplifier?

## Why it matters

Equal vs weighted summing changes balance between BGM and SFX channels; digital headroom must prevent clipping when all 8 channels are at attenuation 0.

## What the references say

- **T** (`crates/top-psg/src/lib.rs`, `crates/top-audio/src/sms.rs`): each `Psg` exposes `channel_levels_milli()` summed to 4,000 milli-levels max (for 4 channels at attenuation 0).
- No System E audio schematic or board-level gain measurement was reviewed in this study (`unknown`).

## How it could be settled

Trace the resistor network from both 315-5124 `SOUND` pins to the audio amplifier IC and measure channel levels with alternating single-PSG test tones on a real System E PCB.

## Current implementation choice

No driver yet. Provisional default: equal-weight mono sum of both `top-psg` instances scaled to prevent full-scale clipping across 8 simultaneous channels (fed identically to L/R).
