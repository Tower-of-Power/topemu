---
system: tdo
component: "3DO board audio stage"
question: "What are the analog LPF transfer function, AK4316 DAC phase, and `ADBIO` mute ramp across FZ-1, FZ-10, GoldStar and Sanyo boards?"
impact: low
impact_note: "optional board-audio presentation profiles only"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1057 — 3DO board analog audio filter response, AK4316 DAC, and mute calibration

- System — `tdo`
- Impact — low
- Source keys and contract — DSPP specification (`crates/top-dspp/src/lib.rs` §4), CLIO specification (`crates/top-clio/src/lib.rs` §5), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What are the exact analog low-pass filter frequency response, output DC offset, `ADBIO` bit 1 mute transistor ramp/attenuation, and DAC part/circuit differences across Panasonic FZ-1 (AK4316), FZ-10, GoldStar GDO-101M, and Sanyo IMP-21J consoles (RCA line-out, controller-port headphone amplifier, and RF modulator mono mix)?

## Why it matters

TopEmu's canonical 48 kHz integer core audio stream (ADR-0005) is purely digital and unaffected, but optional per-board presentation audio profiles require measured analog filter and gain transfer functions.

## What the references say

The Panasonic FZ-1 Technical Guide (§2 p. 2-2, §3-1-8 p. 3-5, §5-1-7 p. 5-6, `official`) identifies the FZ-1 stereo DAC as an AK4316 (16-bit, 8x oversampling, 16.9344 MHz crystal `X200`), 1.4 Vrms output level, transistor muting controlled by power rails and `ADBIO`, a normal LPF buffer to RCA and controller port, and a mono mixing buffer to the RF modulator. The 1993 Opera Hardware Specification (§3.13.5–3.13.6 p. 76, `official`) cites 1 Vpp @ 600 Ohm and an expected 3-pole analog reconstruction filter. No published bench sweeps were found for FZ-10, GoldStar GDO-101M, or Sanyo IMP-21J.

## How it could be settled

Drive impulse, white-noise, and sine-sweep PCM test tracks through the DSPP on each named console revision and capture RCA line-out and controller-port headphone outputs under known load impedance, plus `ADBIO` bit 1 mute-to-unmute step transients.

## Current implementation choice

Keep the core 48 kHz audio stream strictly linear/unity digital PCM from DSPP `0x3FE`/`0x3FF` with instant digital gating on `AUDOUT.ENABLE` and `ADBIO` bit 1 mute, leaving analog LPF and board-specific gain/mix curves as presentation-only profiles pending bench sweeps.
