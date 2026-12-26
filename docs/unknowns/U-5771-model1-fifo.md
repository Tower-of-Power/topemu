---
system: arcade
component: "Model 1 Coprocessor FIFO"
question: "What are the true queue depths, status bits, transfer strobes and stall boundaries?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5771 — Coprocessor FIFO

## Question

What are the true queue depths, status bits, transfer strobes and stall boundaries?

## Why it matters

An extra pop or partial push desynchronises the entire command stream.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[T 29–44, 100–118] models two 16-word queues with opposite commit halves. [D 779–782]
always reports FFFF. [F 60–180] includes software scheduling machinery.

## How it could be settled

Issue identifiable synthetic words with both half orders and byte masks. Probe status,
waits and accepted transactions around empty, 15, 16 and 17 entries, including reset.

## Current implementation choice

No driver yet. Use two bounded queues with explicit retry state. Keep status readings
provisional.
