---
system: jaguar
component: "Jerry: asynchronous serial"
question: "Does enabling `TINTEN` with an empty holding register interrupt at once, and at which counter phase does the double-shift bug occur?"
impact: low
impact_note: link play only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2857 — UART transmit interrupt and start-bit phase

- System — `jaguar`
- Impact — low — link play only
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Does enabling `TINTEN` with an empty holding register interrupt at once, and at which counter phase does the double-shift bug occur?

## Why it matters

Link drivers depend on the first interrupt.

## What the references say

Virtual Jaguar interrupts only when the holding register empties into the shifter. The hardware bug list describes the double shift without the phase.

## How it could be settled

A two-console or loopback ROM.

## Current implementation choice

Edge only; the start-bit bug is not modelled.
