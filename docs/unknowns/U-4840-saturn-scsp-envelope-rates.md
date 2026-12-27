---
system: saturn
component: "SCSP envelope"
question: "Which samples clock the first envelope step, the instant attack threshold and the last waveform fetch?"
impact: high
impact_note: "attack and decay of every sound"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4840 — SCSP envelope rate tables and key rate scaling

## Question

Does every slot see the same counter phase at key-on? Does a negative
KRS + OCT clamp to zero for the attack threshold as well as for the
increment? What happens if a write takes a running attack across 32?
Which sample sees the loop-start flag, and at what attenuation does
the slot stop fetching PCM?

## Why it matters

A note can start at full level or remain quiet even with the same AR.
One sample at loop entry can determine whether decay 1 ever meets DL.
The fetch cutoff is audible with the level multiplier bypassed (SDIR).

## What the references say

Sega specifies zero rates, KRS disable and segment transitions (official,
ST-077-R2 pp. 41–45). The [R-08 derivation](../research/saturn/scsp.md#envelope)
gives the complete sample schedule, step magnitudes and source lines.
Mednafen and Ymir omit FNS and agree on the ordinary rate adjustment.
Their key-on checks differ for negative sums. Mednafen uses the signed
clamp throughout (single-source for that choice).

Sega specifies no waveform memory access at 3FFh (p. 21), the linked
attack cases (pp. 43–45) and SDIR (p. 72), all official. It gives no
first suppressed fetch or intra-sample ordering. Mednafen at
`f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`, `src/ss/scsp.inc:1054–1065,`
`1464–1506,1549,1629–1644` (single-source), checks for 3C0h before the
envelope step, and checks the loop flag before the address comparison.

## How it could be settled

Capture a constant looping sample on the digital output. Move key-on by
one sample at a time for rates 22–25 and record the first four changes.
With AR = 17, KRS = 0 and OCT = −1, distinguish an initial attenuation
of 640 from zero. Repeat at fixed pitch while changing the scaled rate
from 31 to 32 during attack. Check for a freeze at the old level.
Move LSA across an attack step and read the slot monitor on consecutive
samples. With SDIR set, release a ramp from 280h at rate 24. Record the
last nonzero PCM word and compare its index with the 3BFh and 3C0h steps.

## Current implementation choice

[Slot playback](../../crates/top-scsp/src/slot.rs) uses Mednafen's
global sample phase and signed clamp. At 32 or above it starts an
attack at zero and suppresses steps during attack.
The envelope sees loop entry on the following sample. A period starting
at 3BFh still fetches even if its step reaches 3C0h. The next period
stops fetching unless the envelope is bypassed. The
[envelope vectors](../../crates/top-scsp/tests/envelope_vectors.rs)
exercise these predictions through the slot registers.
