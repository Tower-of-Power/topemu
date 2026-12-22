---
system: mld
component: "Disc audio transfer"
question: "What are the true relative delay, gain, mute persistence, fade and overload behaviour of each stem?"
impact: medium
impact_note: mute and gain errors can mask one sound source
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0869 — Mega LD Disc audio transfer

- System — `mld`
- Impact — medium
- Source keys and contract — [video](../../crates/top-core/src/mld/video.rs) and [audio](../../crates/top-core/src/mld/audio.rs) and P0

## Question

What are the true relative delay, gain, mute persistence, fade and overload
behaviour of each stem?

## Why it matters

Data playback can hide analog channel loss. Clipping or a one-pair offset can
defeat phase-sensitive tests.

## What the references say

Pioneer ARP2779 p. 4 and ARP2757 pp. 111–112 (official) show summing and
controls. D:176–289 and R:1255–1265,2182–2247 (single-source, ares) give
post-advance analog lookup and immediate mute despite reports of a fade. The
hardware result is `unknown`.

## How it could be settled

Record isolated tones and summed, opposite-phase and clipping cases against Q
and VBI markers. Write I1E before and after I1F, mute left then right and
reverse, switch back to mode 0, pause and cross audio/data boundaries. Measure
delay, floor level and rise/fall times.

## Current implementation choice

Use reference routing and pair order. Keep the approved final mix saturation
distinct from the pin’s disc-only clamp. No inferred analog filter. R1 is a spec
only. No hack added.
