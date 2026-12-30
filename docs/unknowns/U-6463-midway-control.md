---
system: arcade
component: "T and Wolf control register"
question: "Which extra bank and timing lines are driven by control bit 2 and the high bits?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6463 — T and Wolf control register

## Question

Which extra bank and timing lines are driven by control bit 2 and the high bits?

## Why it matters

Readback and graphics addressing affect page switches.

## What the references say

Midway MK hardware study, lines 255–263,341–346 (single-source). The study assigns bit 5 or bit 11 to the video bank and records a periodic toggle.

## How it could be settled

Trace control writes together with graphics chip selects and VRAM byte enables.

## Current implementation choice

Keep the control latch, decode the documented bank bits and leave bit 2 without a side effect.
