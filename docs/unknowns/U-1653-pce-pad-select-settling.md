---
system: pce
component: "Controller select settling"
question: "How long after changing SEL or CLR is the new pad nibble reliable?"
impact: medium
---
# U-1653 — PC Engine controller select settling

## Question

How long must software wait after changing SEL or CLR before it can reliably
sample the new pad nibble? Does the interval vary with the controller or tap?

## Why it matters

A fast polling routine can rely on immediate input changes in the reference
model. A debugger finding should distinguish an early read from a confirmed
incorrect hardware result.

## What the references say

[Board quirk 10](../../crates/top-core/src/pce/board.rs) describes the signal
levels and records a typical software delay of about 1.25 µs. It does not
establish an electrical minimum for each peripheral.

## How it could be settled

Measure the time from the SEL and CLR edges to stable output at the console
socket, with a standard pad and a tap and with the usual cable lengths.

## Current implementation choice

Keep the reference controller timing. The debugger reports reads before
27 master clocks as an advisory based on the typical software delay.
