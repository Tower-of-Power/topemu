---
system: jaguar
component: "DRAM refresh"
question: "How do the eight-cycle threshold, OP STOP and a REFRATE write interact when they occur close together?"
impact: high
impact_note: "refresh stalls during busy lines and the first access after refresh."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2811 — Refresh threshold and OP STOP

- System — `jaguar`
- Impact — high
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

How do the eight-cycle threshold, OP STOP and a REFRATE write interact when they occur close
together?

## Why it matters

This affects refresh stalls during busy lines and the first access after refresh.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 10–11 and 24 specifies
the rate, batch size and OP STOP drain (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
charges refresh by half-line (single-source).

## How it could be settled

Capture XPCLK, RAS and CAS around the threshold and OP STOP, including overlapping hits and
REFRATE changes.

## Current implementation choice

Queue threshold batches or drain due cycles at OP STOP, then service refresh at a safe grant
boundary.
