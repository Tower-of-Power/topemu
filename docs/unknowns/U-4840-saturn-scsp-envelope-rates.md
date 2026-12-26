---
system: saturn
component: "SCSP envelope"
question: "Which sample clocks the first envelope step, and what happens when key scaling crosses the instant attack threshold?"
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

## Why it matters

A note can start at full level or remain quiet even with the same AR.

## What the references say

Sega specifies zero rates, KRS disable and segment transitions (official,
ST-077-R2 pp. 41–45). The [R-08 derivation](../research/saturn/scsp.md#envelope)
gives the complete sample schedule, step magnitudes and source lines.
Mednafen and Ymir omit FNS and agree on the ordinary rate adjustment.
Their key-on checks differ for negative sums. Mednafen uses the signed
clamp throughout (single-source for that choice).

## How it could be settled

Capture a constant looping sample on the digital output. Move key-on by
one sample at a time for rates 22–25 and record the first four changes.
With AR = 17, KRS = 0 and OCT = −1, distinguish an initial attenuation
of 640 from zero. Repeat at fixed pitch while changing the scaled rate
from 31 to 32 during attack. Check for a freeze at the old level.

## Current implementation choice

[Slot playback](../../crates/top-scsp/src/slot.rs) uses Mednafen's
global sample phase and signed clamp. At 32 or above it starts an
attack at zero and suppresses steps during attack.
