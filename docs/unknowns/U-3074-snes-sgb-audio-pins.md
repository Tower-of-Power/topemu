---
system: snes
component: "SGB analog output"
question: "What are the gain, filtering and mute response of the cartridge audio path?"
impact: medium
impact_note: "board-specific audio accuracy"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3074 — SNES cartridge audio gain and mute response

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — accuracy of Game Boy audio level, filtering and reset/mute transients.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirk 7, references 1, 3, 5, 10 and 12.

## Question

What are the measured gain, AC coupling, clipping and mute behaviour from the SGB cartridge edge to multi-out on each board revision?

## Why it matters

Accuracy of Game Boy cartridge audio level, analog filtering, and reset or mute transients mixed into SNES multi-out depends on measured board gain and coupling.

## What the references say

- **Fullsnes** (single-source): documents the stereo cartridge pins and the mixer mute path.
- **Mesen2** (single-source): gates the GB contribution with the SPC-side mute.
- **Gain and coupling** (unknown): emulator output scales describe only their own mixing conventions.

## How it could be settled

Run separate synthetic GB DAC and S-DSP tones of known amplitude, measure at the cartridge edge and multi-out by side and revision, and capture the responses to APU mute and GB reset.

## Current implementation choice

Use timestamped stereo stems, the nominal integer scale in the composition contract and the console output gate.
