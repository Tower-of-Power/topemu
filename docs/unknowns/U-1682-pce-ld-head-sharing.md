---
system: pce
component: "LD-ROM² head arbitration"
question: "Which modes, stops, position and latency apply when SCSI commands and player registers share the head?"
impact: high
impact_note: affects loading, video sync and stops
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1682 — Head arbitration between SCSI and LaserDisc registers

- System — `pce`
- Impact — high
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirks 12–16

## Question

When CD-ROM² SCSI commands and player registers both drive the head, which
movement modes, stops and status bits still apply, what position is reported
during a seek and on arrival, and how long does a seek take?

## Why it matters

LD-ROM² titles load data and play video from the same head. A wrong rule hangs a
loader, skips frames or misses a stop.

## What the references say

ares keeps one head; a SCSI command sets a finite end sector which disables step
and scan strides until a register seek. It updates position only on arrival and
advances one extra sector on that tick, and its latency formula is marked as a
placeholder. Geargrafx follows it without the extra sector on paused arrival.

## How it could be settled

On hardware, start a SCSI read and audio play while a step or scan mode and a
stop point are armed; log position, status and timing.

## Current implementation choice

Follow ares, but land exactly on the seek target.
