---
system: jaguar
component: "Jerry: timers"
question: "Is a timer with N = M = 0 stopped, does writing one register restart both stages, and what do the readback registers show mid-period?"
impact: low
impact_note: programs use nonzero values
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2856 — Timer zero values, restart and readback phase

- System — `jaguar`
- Impact — low — programs use nonzero values
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Is a timer with N = M = 0 stopped, does writing one register restart both stages, and what do the readback registers show mid-period?

## Why it matters

Short delays and profiling loops read these.

## What the references say

The manual says writing presets the counters and the range starts at four. Virtual Jaguar and MAME stop a timer only when both are zero. Only Virtual Jaguar models readback.

## How it could be settled

A console ROM that samples the readback registers against the GPU after each kind of write.

## Current implementation choice

Both zero stops; any write restarts the period; readback from clocks remaining.
