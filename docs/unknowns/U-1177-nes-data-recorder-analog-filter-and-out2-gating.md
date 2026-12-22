---
system: nes
component: "Family BASIC Data Recorder (`HVC-008`)"
question: "What are the exact analog HPF/LPF corners and comparator hysteresis through `HVC-007`, and does `OUT2 = 0` mute `$4016` D1 playback while keeping `OUT0` record live?"
impact: medium
impact_note: "real `.wav` tape import fidelity and keyboard/tape isolation"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1177 — Family BASIC Data Recorder (`HVC-008`) analog filter thresholds and `OUT2` gating

- System — `nes`
- Impact — medium
- Source keys and contract — Family BASIC Keyboard, Data Recorder and Famicom 3D System (`crates/top-io/src/nes_famibasic.rs`), `S-NES-FAMIBASIC` #862, M-NES epic #353

## Question

What are the exact high-pass/low-pass corner frequencies, comparator hysteresis thresholds, and polarity inversions across the `HVC-007` `CD4069` cassette pass-through circuit and `HVC-008` tape deck, and does `OUT2 = 0` electrically force `$4016` D1 playback to logical `0` while keeping `OUT0` record output live on all `HVC-007` revisions?

## Why it matters

Importing real-world analog cassette `.wav` captures requires turning AC-coupled, head-differentiated audio into reliable 1-bit comparator levels without dropping sync pulses or inverting FSK edges. Furthermore, tape software depends on `OUT2 = 0` isolating the keyboard matrix and playback input during saves while `OUT2 = 1` enables `$4016` D1 reads during loads.

## What the references say

Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`: `Core/NES/Input/FamilyBasicDataRecorder.h:117-143`) and ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`: `ares/fc/expansion/family-keyboard/family-keyboard.cpp:89-92,226`; `famicom-data-recorder.cpp:26-36,92,115`) both gate `$4016` D1 playback readback on `OUT2 == 1` (returning `0` when `OUT2 == 0`) while passing `$4016` `OUT0` writes to the recorder unconditionally regardless of `OUT2` (`consensus` for logical gating). Neither models analog RC filtering or hysteresis. NESdev wiki (`Family_BASIC_Data_Recorder`) documents a ~100 Hz first-order high-pass filter and attenuator on the `OUT0` save path, a ~800 Hz high-pass filter and 1-bit discretization on the `LOAD` playback path, and `OUT2 = 0` forcing playback readback to 5 V (logical `0` at the CPU) (`single-source`).

## How it could be settled

Measure the `HVC-007` `SAVE`/`LOAD` 3.5 mm jacks and DA-15 pins 10, 12, and 13 with an oscilloscope and signal generator sweeping frequency, amplitude, DC bias, and `OUT2` state on a physical `HVC-007` + `HVC-008`.

## Current implementation choice

Gate `$4016` D1 playback on `OUT2 == 1` (returning `0` when `OUT2 == 0` or stopped), pass `OUT0` to the tape recorder unconditionally regardless of `OUT2`, and model tape media as a deterministic 1-bit comparator bitstream converted at `.wav` import time (following `crates/top-a2600/src/cart/tape.rs`).
