---
system: snes
component: "SNES canonical audio"
question: "Which all-integer resampling kernel (box integration, linear, or Q15 polyphase sinc) should project 32,040 Hz onto the ADR-0005 48,000 Hz grid?"
impact: medium
impact_note: "defines SNES canonical audio_projection() identity in ADR #869."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1559 — Canonical 32,040 Hz to 48,000 Hz integer resampling kernel choice

- System — `snes`
- Impact — medium
- Source keys and contract — S-DSP specification (`crates/top-sdsp/src/lib.rs` §10), S-SNES-APU #852, M-SNES ADR #869, C-SNES-APU #887

## Question

Which deterministic integer resampling kernel in `top-audio` should project the native `32,040 Hz` (`267/400`) or `32,000 Hz` (`2/3`) S-DSP stereo stream onto TopEmu's canonical `48,000 Hz` grid under ADR-0005 §4: exact interval/area integration (box hold, matching MD FM), linear interpolation, or a Q15 windowed-sinc polyphase FIR?

## Why it matters

The canonical 48 kHz projection is part of machine identity and savestate hashes (ADR-0005 §4). Because S-DSP audio is already band-limited to `16 kHz` (Nyquist at `32 kHz`), upsampling by `~1.498×` (`400/267`) with a naive sample-and-hold box filter introduces ~1.5 dB passband droop near 12–15 kHz and imaging above 16 kHz, whereas a compact Q15 polyphase windowed-sinc filter preserves flat passband response and rejects 16–24 kHz images at modest fixed integer cost and bounded history size.

## What the references say

ADR-0005 §4 (`docs/adr/0005-presentation-enhancement-integrity.md:387–430`) uses a Q15 63-tap Blackman-windowed sinc for MD PSG decimation and exact integer interval integration for MD FM, requiring zero floating-point arithmetic, exact retained rational phase, serialized history state, and a single final saturation to `i16`. Mesen2 (`20ba206c`: `Core/SNES/Spc.cpp:388–395`) hands the native `32,040 Hz` buffer to a host floating-point resampler (`SoundMixer`), and ares (`f14ca405`: `ares/sfc/dsp/dsp.cpp:17–19,191–193`) streams `f64` frames at `apuFrequency() / 768.0` to ruby's resampler — neither defines an integer canonical 48 kHz digest contract.

## How it could be settled

Measure host-instruction cost, passband flatness, image rejection, and savestate size of candidate all-integer Q15 polyphase sinc vs integer Hermite/area kernels in ADR #869 and lock the chosen kernel into the SNES `audio_projection()` identity before #887 ships.

## Current implementation choice

Pin the exact rational phase arithmetic in `top-sdsp` §10 (`267/400` at `32,040 Hz`, `2/3` at `32,000 Hz`, integer `(native_sample_index, phase_num)` state with zero floats) and defer the final integer kernel tap-count selection to ADR #869 (`M-SNES ADR`).
