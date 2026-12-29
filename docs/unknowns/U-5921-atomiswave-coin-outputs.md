---
system: arcade
component: "Atomiswave meters, lockouts and chute levels"
question: "What are the active levels, pulse qualification and readback rules for the base and extension coin circuits?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5921 — Meters, lockouts and chute levels

## Question

What are the active levels, pulse qualification and readback rules for the base
and extension coin circuits?

## Why it matters

A steady output level must not produce multiple mechanical counts.

## What the references say

S p. 5 (official) identifies the pins. M 435–494 assigns candidate bits. F8
49–144 limits input duration and ignores the base output write.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Trace 280, 288 and 28C with the corresponding pins for short and held closures,
locked chutes, free play and service credits. Count actual output transitions.

## Current implementation choice

No driver yet. Model switch levels and keep a timestamped output latch. Avoid a forced initial
coin sample and host-timed pulses.
