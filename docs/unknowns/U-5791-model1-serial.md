---
system: arcade
component: "Model 1 Sound serial interrupt timing"
question: "How are UART clocks, ready edges, CTS and FM interrupt pins wired?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5791 — Sound serial interrupt timing

## Question

How are UART clocks, ready edges, CTS and FM interrupt pins wired?

## Why it matters

Losing the initial ready event or reasserting early can stop sound commands.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 839–872, 1849–1859] leaves the main UART input clock uncertain. [A 53–84, 124–147]
connects receive ready to level 2. [W 11–21] omits chip-clock delays.

## How it could be settled

Trace TX, RX, ready, CTS, mask writes and both CPU acknowledge cycles during back-to-back
transfers, overrun and reset. Check YM timer output for continuity to the CPU.

## Current implementation choice

No driver yet. Start from async serial clocks with explicit in-flight bits. Do not invent
a periodic sound IRQ.
