---
system: gb
component: "DACs and analog filter stage"
question: "What are the hardware-measured per-channel DAC transfer curves, discharge ramps, DMG all-DACs-off capacitor hold, VIN gain, and headphone/speaker HPF/LPF responses across DMG, MGB, CGB and AGB?"
impact: medium
impact_note: "board-accurate analog presentation presets and canonical HPF pole verification"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2035 — Per-channel DAC curves, discharge transients, and board analog filters

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

What are the measured per-channel DAC transfer curves (any step non-linearity, attack/decay RC curves when toggling a DAC, and the DMG all-DACs-off coupling-capacitor hold), `NR50` gain linearity, `VIN` input impedance/gain, and analog high-pass/low-pass filter responses on headphone and speaker outputs for DMG, MGB, CGB, and AGB?

## Why it matters

Digital mixing and canonical 48 kHz integer projection require a pinned deterministic integer filter, while hardware-authentic presentation presets (DMG vs MGB vs CGB vs AGB headphone and speaker sound) require measured analog transfer functions rather than ad-hoc constants.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:21–24, 309–419, 2185`) models a linear inverted DAC (`0xF - 2*v`), synthetic smoothstep attack/decay ramps (`20,000 / sample_rate`), a DMG-only mixer disconnect when all four DACs are off (noting measurement on a single DMG of unconfirmed CPU revision), and a single high-pass pole `0.999958^(clock_rate / sample_rate)` across all models (plus uncalibrated heuristic power/LCD/HALT interference). Pan Docs (`728441ad`: `src/Audio_details.md:107, 114–120, 225–245`) states that the HPF is steeper on AGB than CGB and steeper on CGB than DMG, and gives pole constants `0.999958` (DMG) and `0.998943` (MGB/CGB) at 4,194,304 Hz without specifying measurement load or jack. mGBA (`568c431e`: `src/gb/audio.c:19, 809–813`) uses a single fixed-point filter coefficient `65368/65536`. ares (`f14ca405`: `ares/gb/apu/apu.cpp:20`) attaches a generic 20 Hz first-order high-pass filter.

## How it could be settled

Controlled swept-tone and step-response recordings on DMG-B, MGB, CGB-C/E, and AGB-A headphone jacks and speakers under known resistive loads, driving individual DAC codes `0..15`, `NR50` steps `0..7`, and DAC/NR51 toggles.

## Current implementation choice

Canonical `top-gb-apu` + `top-audio` output uses linear inverted integer DAC mapping (`15 - 2*v` on DMG/MGB/CGB; SameBoy's digital mixer polarity with inverted CH3 on AGB GB-host mode), integer area integration on the exact `131,072 / 375` ticks-per-sample 48 kHz grid, and a pinned fixed-point integer first-order HPF (DMG pole derived from `0.999958` at 4,194,304 Hz). Board EQ, DAC smoothstep/non-linearity, speaker mono fold, and power-rail interference remain presentation-only in `top-enhance`.
