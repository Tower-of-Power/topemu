---
system: arcade / cps_changer
component: "CPS-1 Audio timing"
question: "What are the measured latch, SS, analogue mix and Dash handshake timings?"
impact: medium
impact_note: "Sound synchronisation, pitch and stereo playback"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5620 — CPS-1 Audio timing

## Question

What are the measured latch, SS, analogue mix and Dash handshake timings?

## Why it matters

An early read can lose a sound command. Incorrect SS timing changes sample pitch.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 9, [D 290–312, 3966–3979, 4025–4029], [O 164–170] and [Q 10–26] (single-source). The
Dash interrupt rate comes from another system. Divider changes, coincident accesses,
unpopulated banks, ready latency and analogue gains need direct evidence.

The standard mono routes [D 3972–3978] weight each FM output at 0.35 and ADPCM at 0.30.
The reference scales the signed sample streams by their respective full scales of 32768
and 2048 [O 338–353], `src/devices/sound/ymopm.h:13–19` and
`src/devices/sound/ymfm_mame.h:265–275` at the same MAME revision (single-source).
These digital ratios leave the physical output levels and filtering open.

## How it could be settled

Timestamp CPU strobes, timer IRQ, SS and ADPCM output around a command and a rate change.
Measure isolated FM and sample levels. On Dash separately count Z80 interrupts and time
command-to-ready transitions and invalid bank reads.

## Current implementation choice

The standard board holds native chip samples between clock edges. The 48 kHz mono mixer
converts the signed 12-bit ADPCM output to the 16-bit FM scale and applies the reference
ratios before a single final division. The chip still saturates its four-voice sum to
12 bits. Measure that overload behaviour separately from the board gains.
