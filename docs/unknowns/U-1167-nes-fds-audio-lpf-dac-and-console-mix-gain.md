---
system: nes
component: "FDS audio `~2 kHz` LPF & mix gain"
question: "What are the measured `~2 kHz` analog LPF curve, DAC quantization, and 2A03 mix ratio on `HVC-001`, `HVC-101`, and Sharp Twin Famicom?"
impact: medium
impact_note: "FDS wavetable aliasing rolloff and relative soundtrack balance (`U-1130`)"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1167 — FDS audio analog `~2 kHz` low-pass filter, 6-bit DAC quantization, and console mix gain

- System — `nes`
- Impact — medium
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

What are the exact measured frequency response (1-pole vs multi-stage RC/op-amp rolloff around `~2 kHz`), DAC amplitude quantization (6-bit integer truncation vs analog current-ladder scaling), and peak volume ratio relative to a 2A03 pulse channel across stock `HVC-001` + `HVC-023`, `HVC-101` (AV Famicom), and Sharp Twin Famicom (`AN-500B` / `AN-505-BK`) hardware?

## Why it matters

FDS soundtracks rely heavily on the `~2 kHz` analog low-pass filter to smooth 6-bit wavetable aliasing and on balanced mixing against 2A03 pulse/triangle/noise/DMC channels; omitting the filter or mis-scaling gain makes FDS tracks sound overly bright or mismatched in volume (companion to `U-1130`).

## What the references say

NESdev Wiki hardware measurements report peak FDS amplitude at approximately `2.4×` a single 2A03 pulse channel at volume 15 on stock `HVC-001` + `HVC-023` (with louder/distinct balance on Sharp Twin Famicom) and an analog low-pass filter approximated by a 1-pole `~2,000 Hz` cutoff. Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/FdsAudio.cpp:53-55`, `Core/NES/NesSoundMixer.cpp:178-186`) truncates DAC output to `0..=63` (`(wave * level) / 1152`), applies linear mixer weight `* 20` (`≈ 1.69×` a single 2A03 pulse), and omits the `2 kHz` LPF. ares (`f14ca405`: `ares/fc/fds/audio.cpp:105-110`) uses the identical `0..=63` truncation, outputs `output / 255.0 * 0.5`, and also omits the `2 kHz` LPF.

## How it could be settled

Sweep-tone and step-response audio captures from identified `HVC-001` + `HVC-023`, `HVC-101` + `HVC-023`, and Sharp Twin Famicom units driving known `$4040–$407F` square/impulse wavetables alongside 2A03 pulse reference tones, fitting exact Q16 filter coefficients and gain ratios.

## Current implementation choice

Use the consensus `0..=63` integer DAC formula in `FdsAudio` and a pinned deterministic `#![no_std]` integer gain + Q16 `2,000 Hz` 1-pole LPF (`alpha = 15_095 / 65_536` at `48 kHz`) contract in `top-audio::nes` (`mixer_rev = 1`), keeping board-variant analog EQ coloration in `top-enhance` presentation pending bench calibration alongside `U-1130`.
