---
system: snes
component: "S-DSP DAC / analog"
question: "What is the exact ~37-sample FLG.6 mute DAC transient and per-board analog frequency response across SHVC-SOUND, GPM/RGB, 1CHIP, and SNS-101?"
impact: low
impact_note: "host presentation (top-enhance) analog filters only."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1557 — S-DSP FLG.6 mute DAC transient and per-board analog audio filtering

- System — `snes`
- Impact — low
- Source keys and contract — S-DSP specification (`crates/top-sdsp/src/lib.rs` §9, §10), S-SNES-APU #852

## Question

What is the exact waveform and cause of the reported ~37-sample DAC transient when S-DSP `FLG.6` (mute) toggles on real hardware, and what are the measured analog frequency responses, stereo crosstalk, and output gains across `SHVC-SOUND` (`µPD6376` DAC), `GPM`/`RGB`, `1CHIP`, and `SNS-101` boards?

## Why it matters

Accurate host presentation profiles (`top-enhance`) benefit from real per-board analog RC filter models, and hardware audio test suites measuring `FLG.6` mute transitions observe a non-instantaneous analog settling curve on physical consoles.

## What the references say

Both Mesen2 (`20ba206c`: `Core/SNES/DSP/Dsp.cpp:324–332`) and ares (`f14ca405`: `ares/sfc/dsp/echo.cpp:95–102`) output digital `(0, 0)` immediately whenever `FLG.6 == 1`, while ares notes that real hardware mute gates the DAC analog path and produces an approximately 37-sample pulse when first muted (attributed to blargg's hardware observations). Neither emulator models per-board analog RC filtering inside the digital S-DSP core.

## How it could be settled

Audio-interface captures (MDFourier-style sweeps and `FLG.6` step-response recordings) on `SHVC-CPU-01`, `SNS-CPU-GPM`, `SNS-CPU-1CHIP`, and `SNS-101` consoles, measuring both the Multi-Out stereo lines and the digital I2S/serial lines into the `µPD6376` DAC to separate digital zeroing from analog DAC muting.

## Current implementation choice

Emit clean digital `(0, 0)` when `FLG.6 == 1` in `top-sdsp` (`consensus` for canonical digital state), keeping any analog board EQ or DAC mute ramp strictly in host presentation (`top-enhance`) outside the canonical ADR-0005 audio digest.
