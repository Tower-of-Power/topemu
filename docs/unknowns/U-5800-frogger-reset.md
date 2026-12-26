---
system: arcade
component: "Frogger clock and reset"
question: "What phase, bus levels and reset fan-out apply across revisions?"
impact: medium
filed_from: "[Board research](../research/frogger/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5800 — Frogger clock and reset

## Question

What phase, bus levels and reset fan-out apply across revisions?

## Why it matters

Affects polling, inter-CPU races and watchdog recovery.

## What the references say

See the [source list](../research/frogger/README.md#evidence).
Drawings pp. 86–92 (official) show separate oscillators and a counter. Reference [2] (single-source) gives the watchdog period but no measured phase.

## How it could be settled

Capture reset, both clocks, data and interrupt pins during power-up and timeout.

## Current implementation choice

Start with zero RAM, idle high reads and phase zero. At a shared dot process video, main, then sound and output. Reset CPUs, PPIs and AY, retaining clocks, RAM, inputs and meter counts.
