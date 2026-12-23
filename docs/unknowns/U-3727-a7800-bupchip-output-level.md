---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "How does the BupChip turn the 16-bit stereo mix of its engine into 10-bit mono, and how loud is the result against the TIA at the console audio output?"
impact: medium
impact_note: "The balance between music and sound effects is audible all the time."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3727 — BupChip output format and level against the TIA

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **medium**

## Question

How does the BupChip turn the 16-bit stereo mix of its engine into 10-bit mono, and how loud is the result against the TIA at the console audio output?

## Why it matters

Music on the BupChip plays together with effects on the TIA. The balance is a matter of taste on hardware too, but the default should be close to a cartridge as it was shipped.

## What the references say

- The cartridge renders 48 kHz, 10-bit, mono (official, AtariAge topic 290610, 2020-03-16). The downmix, the rounding and the behaviour at overflow are not described.
- The cartridge has a volume knob, and its author states that the console mix differs among units and between regions (official, AtariAge topic 285896). There is no single correct ratio.
- ProSystem adds the 16-bit stereo output at unity to a TIA signal with a peak of 30,720 (`libretro.c` lines 146-240). The MiSTer core also ends at unity, with a TIA peak of 16,383 (`rtl/top.sv` lines 594-631). The two differ by about 5.5 dB.
- The author's emulator lowers the TIA to 2/3 when it mixes in the BupChip (official, version history 0.9.3.1).
- The console side of the network is in [U-1836](U-1836-a7800-cart-audio-level.md).

## How it could be settled

Record a cartridge with the factory knob position at the audio output: one BupChip song with a known peak, then one full-volume TIA tone. The step size of a quiet song shows the 10-bit conversion.

## Current implementation choice

[The implementation](../../crates/top-a7800/src/bupchip/mod.rs) uses the average of both sides at unity, 16 bits, with the TIA at the level it has on every other cartridge.
