---
system: arcade
component: "T-Unit ADPCM handshake"
question: "Which latch and polarity feed the main sound status read?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6472 — T-Unit ADPCM handshake

## Question

Which latch and polarity feed the main sound status read?

## Why it matters

The main processor waits for acknowledgement during diagnostics.

## What the references say

Midway MK hardware study, lines 226–238,258–259 (single-source). The Y status remains asserted briefly after the CPU consumes the command. The T signal is uncertain.

## How it could be settled

Capture the 6809 IRQ, read strobe and host status under repeated commands.

## Current implementation choice

Return one when ready on T. Hold busy through the same ten microseconds used on Y.
