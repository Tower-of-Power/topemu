---
system: jaguar
component: "CPU and Jerry adapter"
question: "What are the 68000 and Jerry synchronization delays, and can another master run between the beats of a split request?"
impact: high
impact_note: "write visibility, read sampling and grant boundaries on narrow targets."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2813 — Split transfer and external handshake

- System — `jaguar`
- Impact — high
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

What are the 68000 and Jerry synchronization delays, and can another master run between the
beats of a split request?

## Why it matters

This affects write visibility, read sampling and grant boundaries on narrow targets.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 120–128 describes
strobes, narrow target expansion and ROM timing (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
estimates a one-tick interword pause for DSP longs.

## How it could be settled

Capture AS, DTACK, BGACK and memory strobes across 8-, 16- and 32-bit target beats,
including wait requests and higher-priority contenders.

## Current implementation choice

Keep the grant across Tom's narrow-target expansion of a single request. Use separate 68000
word cycles and the bus spec's initial handshake timing.
