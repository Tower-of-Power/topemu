---
system: arcade
component: "Wolf PIC reset"
question: "How long after a rising MCLR edge can U64 sample the strobe?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6484 — Wolf PIC reset

## Question

How long after a rising MCLR edge can U64 sample the strobe?

## Why it matters

The first challenge can overlap reset release.

## What the references say

Midway MK hardware study, lines 369–375 (single-source). The reset line is controlled by bit 5 of I/O register 1.

## How it could be settled

Sweep strobe phase around release and record the first response and ready edge.

## Current implementation choice

Drive MCLR at the register write and allow execution at the next scheduled PIC instruction edge.
