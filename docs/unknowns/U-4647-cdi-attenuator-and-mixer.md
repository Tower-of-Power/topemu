---
system: cdi
component: "Audio attenuator and mixer"
question: "What are the Mono-I attenuator step quantization, 45+ dB floor, rounding, SLAVE 0xC0..0xCF low-nibble mute bits, and ADPCM/CD-DA mixing clip point on hardware?"
impact: low
impact_note: "gain accuracy below -44 dB, per-channel mute decoding on SLAVE, and overload clipping behaviour"
filed_from: "[CD-i audio attenuator and mixer](../../crates/top-cdi/src/audio.rs) (issue #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4647 — CD-i attenuator step quantization, SLAVE mute nibble and mixing saturation

## Question

On a Mono-I player, does the physical attenuator implement the full Green Book
0–127 dB range in 1 dB steps with bit 7 mute, or does its multiplying-DAC stage
quantize gains coarsely and floor steps 45 and above to silence? How are bits
3–0 of SLAVE channel C command `0xC0..=0xCF` mapped to per-channel mute flags
by the SLAVE firmware, and at what stage do ADPCM and CD-DA sum and saturate?

## Why it matters

It governs gain accuracy below −44 dB, how software that uses the SLAVE
attenuation command mutes individual routing paths, and whether overlapping
ADPCM and CD-DA peaks clip before or after attenuation and cross-routing.

## What the references say

The Philips Green Book, chapter IV figure IV.2 and §6.3 (Audio Mixing Control
Unit, `official`), defines four attenuators (`L → L`, `L → R`, `R → R`,
`R → L`), each controlled by an 8-bit value where bit 7 = `1` mutes the path
and bits 6–0 specify `0..=127` dB attenuation in 1 dB steps, with both ADPCM
and CD-DA routed through the Audio Mixing Control Unit.

MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (`single-source`),
`src/mame/philips/cdislavehle.cpp:38-46`, `:245-260` and
`src/mame/philips/cdicdic.cpp:351-496`, `:1472`, maps attenuation steps through
a 45-entry table (`0..=44`, with 45 and above silent), ignores the low nibble
of command `0xC0..=0xCF`, starts with all four paths open at 0 dB, and applies
attenuation to ADPCM only. Other emulators report that CD-RTOS's `cdapdriv`
packs four per-channel mute bits into bits 3–0 of `0xC0..=0xCF`, but the exact
hardware bit assignment in Mono-I SLAVE firmware has not been verified from a
schematic or hardware trace.

## Current implementation choice

`top_cdi::audio::Attenuator` follows the official Green Book IV.6.3 contract:
four `[LL, LR, RR, RL]` control bytes with bit 7 (`0x80`) muting the path and
bits 6–0 selecting exact `Q2.30` integer gains for `0..=127` dB (computed from
a `Q60` recurrence with zero floating-point math), symmetric nearest-integer
rounding (half away from zero), straight-through unity reset
(`[0, 0x80, 0, 0x80]`), and wide signed summing of 44.1 kHz ADPCM and CD-DA
before the 2×2 matrix and a single final saturation to signed 16-bit PCM.
`top_cdi::slave::Slave` continues to forward the four payload bytes of
`0xC0..=0xCF` unchanged until the Mono-I SLAVE low-nibble bit mapping is
confirmed.

## How to resolve

Inspect the Mono-I schematic and SLAVE 2.0 ROM disassembly for the attenuator
DAC interface and `0xC0..=0xCF` command handler, and measure line output on a
Mono-I player across attenuation steps 0, 6, 20, 44, 45, 60 and 90 dB, with
each `0xC0..=0xCF` command nibble and under simultaneous ADPCM and CD-DA
signals.
