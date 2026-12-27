---
system: saturn
component: "SCSP external input"
question: "When does each CD-DA pair reach EXTS, can the CPUs read it, and can the external paths overload before the final mix?"
impact: medium
impact_note: "phase and headroom when mixing CD audio with an effect or a slot"
filed_from: "[SCSP rule 18](../../crates/top-scsp/src/lib.rs) (issue #2847)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4849 — SCSP external input phase and headroom

## Question

Do both channels change together before DSP step zero? Can an early step,
a late step, a CPU read and the output mixer see different pairs in one
period? Does a full-scale external input have the same headroom as an
effect return when the two cancel or reinforce each other?

## Why it matters

One sample of skew leaves a transient when a program mixes a signal with
its inverse. An early limit would distort peaks even if a later send
cancels them.

## What the references say

- Sega's [SCSP User's Manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf),
  ST-077-R2-052594, pp. 80, 87–88, 107 (official), places the external
  words in the output mixer with independent send and pan. It calls
  EXTS inaccessible and warns about overflow before master volume.
  It does not give a latch edge or the widths of the partial sums.
- [Mednafen](https://github.com/libretro-mirrors/mednafen-git/blob/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss/sound.cpp#L257-L263)
  (`src/ss/cdb.cpp:2100–2120,2514–2525`, `src/ss/sound.cpp:257–263`,
  `src/ss/scsp.inc:938–943,1275,1452,1666–1699`, single-source) takes a
  pair or silence before the DSP pass. Reads see both words. The dry
  sends join the other sources before master gain and clipping.
- [Ymir](https://github.com/ymir-emu/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/src/ymir/hw/scsp/scsp.cpp#L989-L1058)
  (`libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:989–1058`, single-source)
  fills the next pair after emitting a sample, with zeros on underrun.
  It also limits the combined output after master gain. Neither model
  establishes the phase of the physical serial input.

## How it could be settled

Capture the digital input and DAC words together. Send isolated pulses
on alternating channels and return the negated input through early and
late DSP steps in separate runs. Check for residuals and compare timed
reads at EE0h and EE2h with the pulses. Repeat with two positive sends
of 24,000 and a cancelling slot of −24,000 at full master gain. A 16-bit
limit on the two sends alone would leave 8,767 in place of 24,000.

## Current implementation choice

Latch both words before step zero each period and keep them readable
until the next pair, including during mute. An absent pair supplies
zeros. Use the shared [mixer](../../crates/top-scsp/src/mix.rs) without
an external limiter. [U-4845](U-4845-saturn-scsp-mixer-rounding.md)
covers the common master gain and DAC.
