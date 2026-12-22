---
system: pcfx
component: "DIV and FPP abort windows and latency"
question: "At which internal clocks are pending interrupts accepted during DIV/DIVU and FPP, and do operand classes change the acceptance window or trap priority?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1705 — DIV and FPP abort windows and latency

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

At which internal clocks are pending interrupts accepted during DIV/DIVU and FPP, and do operand classes change the acceptance window or trap priority?

## Why it matters

An IRQ around a long operation can change whether results are visible and which PC is saved.

## What the references say

NEC Chapter 6 lists abortable operations (official). Mednafen completes them atomically using fixed costs (single-source). FE_game hwtest6 page 10 measured 12-clock unit signed divisors and longer ordinary divides; page 13 measured FPP latency for selected operands (hw-measured).

## How it could be settled

Slide a timer interrupt across each operation with a preloaded result sentinel. Record EIPC, PSW and the destinations before RETI with both hot and cold vector fetches.

## Current implementation choice

Use reference counts and sample before final commit at internal-clock boundaries. On abort leave outputs unchanged and restart the opcode.
