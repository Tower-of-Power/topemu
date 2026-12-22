---
system: lynx
component: "Mikey audio / stereo"
question: "What causes ultrasonic (`< 32` ticks) silence on hardware, what are the exact `ATTEN_A–D`/`MPAN`/`MSTEREO` gain curves and reset values, and what is the board analog LPF response?"
impact: medium
impact_note: "Ultrasonic silent clock channels and Lynx II stereo balance"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2217 — Audio ultrasonic cutoff, Lynx I/II stereo attenuation curves, and analog output filter

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What causes high-rate audio channels (`backup = 0`, 1 µs source) to be inaudible on hardware (pure analog low-pass attenuation versus digital gating), what are the exact resistor-ladder/attenuation linearity curves for `ATTEN_A–D`, `MPAN`, and `MSTEREO` on Lynx II versus mono summing on Lynx I, what are the cold-reset values of `ATTEN_A–D`, `MPAN`, and `MSTEREO`, and what is the real board analog low-pass filter response?

## Why it matters

Commercial sound drivers rely on inaudible ultrasonic channel rates (often `backup = 0` at 1 µs) as silent LFSR clock sources or dummy timers, and Lynx II stereo titles rely on exact `ATTEN_A–D`, `MPAN`, and `MSTEREO` gain scaling and reset defaults.

## What the references say

Gearlynx (`29d44b80`: `src/mikey.cpp:749–754`, `src/mikey_inline.h:1607–1638`, `src/audio_inline.h:26–83`, `src/audio.cpp:54,95–107`) suppresses mixing a channel (`internal_mix = false`) when counting is enabled and effective period `(backup + 1) * period_cycles < 32` ticks (500 kHz), keeps `internal_mix = true` when counting is disabled (allowing direct PCM writes to `AUDnOUTVAL`), resets `ATTEN_A..D`, `MPAN`, and `MSTEREO` to `$00`, scales Lynx II stereo linearly by `(sample * att) / 15` (`15` when `MPAN` bit is 0, `0` when `MSTEREO` bit is 1), and applies a 1 kHz single-pole LPF at 44.1 kHz. Holani (`7871f5cc`: `src/mikey/timers/audio_timer_registers.rs:38–40`, `src/mikey/registers.rs:8–33,103–109`) only disables an audio timer when `backup == 0 && feedback == 1`, initializes `ATTEN_A..D = $FF`, and has inverted `MSTEREO` logic (treating bit `1` as enabling attenuation rather than disabling the channel). Felix (`f5a9cda3`: `libFelix/Mikey.cpp:277–300,451–475`) resets `ATTEN/MPAN/MSTEREO` to `$00`, uses `(nibble << 2)` vs `0x3c` (`0..60`), and swaps left/right bits in `MSTEREO`/`MPAN`. MAME (`043dda96`: `src/devices/sound/lynx.cpp:477–525`) scales linearly by `0..15` with no ultrasonic cutoff and no analog LPF.

## How it could be settled

Audio bench recordings (oscilloscope / spectrum analyzer) from Lynx I and Lynx II headphone and speaker outputs sweeping `ATTEN_A–D` (`0..15`), `MPAN`, `MSTEREO`, ultrasonic channel periods (`16, 32, 48, 64` ticks), and cold-boot register readbacks.

## Current implementation choice

Gearlynx's model: `ATTEN_A–D`, `MPAN`, and `MSTEREO` reset to `$00`; Lynx I mixes all four channels equally to mono (ignoring `$FD40–$FD50` writes); Lynx II disables a channel ear when its `MSTEREO` bit is `1`, applies `att / 15` when its `MPAN` bit is `1`, and uses full scale (`15/15`) when its `MPAN` bit is `0`; channels with `ENABLE_COUNT = 1` and effective clock period `< 32` master ticks are muted in the digital mix (while still advancing LFSR and link outputs). Analog LPF presentation belongs in `top-audio` outside the canonical digital stems.
