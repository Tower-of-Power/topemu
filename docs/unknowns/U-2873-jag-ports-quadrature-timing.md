---
system: jag
component: controller ports
question: "What pulse rates do real mice and rotaries produce, where do they rest, and does any program poll without rewriting the row code?"
impact: low
impact_note: optional devices
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2873 — Mouse and rotary timing and rest position

- System — `jag`
- Impact — low
- Source keys and contract — [port specification](../../crates/top-core/src/jag/ports.rs), S-JAG-IO #571, M-JAG epic #523

## Question

What pulse rates do real mice and rotaries produce, where do they rest, and does any program poll without rewriting the row code?

## Why it matters

A poll-clocked encoder that never advances would freeze such a program; a wrong rest position shows as a phantom direction at start.

## What the references say

Virtual Jaguar advances one state per armed poll and rests at (1,1). No source states a rest phase. Pins and line citations are in the specification.

## How it could be settled

Capture the lines of a real rotary and mouse adapter, and trace row writes of titles that support them.

## Current implementation choice

One state per armed poll, rest (1,1), queue of 64 states.
