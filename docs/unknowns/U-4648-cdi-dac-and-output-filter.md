---
system: cdi
component: "Audio DAC and output filter"
question: "Which stereo DAC, oversampling digital filter, analogue reconstruction low-pass, DC-blocking coupling network and clipping headroom follow the Audio Mixing Control Unit on a Mono-I player?"
impact: low
impact_note: "frequency response, phase, DC offset and overload behaviour of line output; no program can observe it"
filed_from: "[CD-i audio output stage](../../crates/top-audio/src/cdi.rs) (issue #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4648 — CD-i Mono-I DAC, reconstruction filter and analogue output stage

## Question

After the Audio Mixing Control Unit (Green Book IV.6.3), which physical DAC
chip, oversampling digital filter, analogue reconstruction low-pass filter,
AC-coupling DC blocker and output headroom sit on the Mono-I audio path? Does
the hardware apply 50/15 µs de-emphasis digitally at each source rate before
resampling, in a single stage at 44.1 kHz, or as an analogue switched RC
network after the DAC?

## Why it matters

It determines the exact passband ripple, roll-off near Nyquist, group delay,
DC-blocking behaviour and clipping characteristics at the RCA line output of a
Mono-I player. No guest software can read back the analogue output, so
execution and timing are unaffected.

## What the references say

The Philips *CD-i Full Functional Specification* (Green Book), chapter IV
figure IV.2 and §6.3 (`official`), places the Audio Mixing Control Unit before
the stereo audio output and defines the 50/15 µs emphasis flag for ADPCM
sectors alongside Red Book CD-DA emphasis, without mandating a particular DAC
IC, oversampling filter or analogue low-pass topology.

MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (`single-source`),
`src/mame/philips/cdicdic.cpp:351-496`, applies digital de-emphasis to ADPCM
streams and routes samples directly to its host sound stream without modelling
a Mono-I DAC chip, oversampling filter or analogue reconstruction stage. No
Mono-I audio schematic or line-output frequency sweep has been measured in this
repository.

## Current implementation choice

`top_audio::cdi` follows ADR-0005 §4 and ADR-0054 §2:

- Optional 50/15 µs un-prewarped bilinear-transform digital de-emphasis
  (`Deemphasis` and `FilterMemory`) is applied per source rate (44.1 kHz CD-DA,
  37.8 kHz level A/B ADPCM, 18.9 kHz level C ADPCM) with exact unity DC gain,
  exact 15/50 Nyquist gain and bumpless bypass (at 18.9 kHz, the un-prewarped
  bilinear transform rolls off ~1.3–3 dB faster in the upper band than an
  analogue 50/15 µs shelf).
- Mixed, attenuated 44.1 kHz stereo pairs from `top_cdi::audio::Attenuator`
  (saturated once to signed 16-bit PCM at the 44.1 kHz DAC boundary) enter
  `top_audio::cdi::CdiOutput`, which projects them onto the canonical 48 kHz
  stereo grid (`top_audio::RATE`) in exact rational lockstep (`160 / 147` on
  `CdiTimebase::AUDIO_SAMPLE` and `CdiTimebase::HOST_SAMPLE`) through
  `top_audio::CdResampler` (48-tap Blackman-Harris windowed sinc) with final
  saturation of resampler overshoot to signed 16-bit PCM.
- No speculative analogue low-pass or DC-blocking colouration is added to the
  canonical stream; the converter runs continuously across board reset so no
  artificial step or click is injected.

## How to resolve

Inspect the Mono-I service manual schematic between the CDIC/PCB5010 audio bus
and the RCA stereo jacks to identify the DAC, de-emphasis circuit and analogue
filter network, and record impulse, swept-sine and full-scale step responses
from a Mono-I player across 37.8 kHz ADPCM, 18.9 kHz ADPCM and 44.1 kHz CD-DA
with emphasis off and on.
