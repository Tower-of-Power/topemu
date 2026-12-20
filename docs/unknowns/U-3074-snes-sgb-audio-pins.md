<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3074 — SNES cartridge audio gain and mute response

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — accuracy of Game Boy audio level, filtering and reset/mute transients.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirk 7, references 1, 3, 5, 10 and 12.

## Question

What are the measured gain, AC coupling, clipping and mute behaviour from the SGB cartridge edge to multi-out on each board revision?

## Evidence and settlement

Fullsnes gives the stereo cartridge pins and the mixer mute path. Mesen2 gates the GB contribution with the SPC-side mute. Emulator output scales describe their own mixing conventions. Run separate synthetic GB DAC and S-DSP tones of known amplitude, measure at the cartridge edge and multi-out by side and revision, and capture the responses to APU mute and GB reset.

## Current implementation choice

Use timestamped stereo stems, the nominal integer scale in the composition contract and the console output gate.
