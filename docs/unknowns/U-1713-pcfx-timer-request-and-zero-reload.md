---
system: pcfx
component: timer
question: "When do the timer request bit and line assert?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1713 — When do the timer request bit and line assert

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

Does TIREQ set on underflow with TIEN = 0, is the interrupt line gated by TIEN and TCE, and what does TMR = 0 do?

## Why it matters

Software can poll TIREQ instead of taking the interrupt, and would never see it set if the reference is wrong.

## What the references say

- The pinned reference sets TIREQ only with TIEN = 1, lets a TCR write drive the line from TIREQ alone, and treats TMR = 0 as 65,536.
- The gate-array manual sets TIREQ on every borrow, asserts the line only with TIEN, TCE and TIREQ all 1, and forbids TMR = 0 (`official`).
- PCFXemu reports a console reading TCR as 06 after running with 02, so TIREQ set without TIEN (`hw-measured`, one project).

## How it could be settled

Run the timer with TCR = 02 and read TCR back; write TCR = 04 and watch ISR; write TMR = 0 and time the underflow.

## Current implementation choice

Follow the reference.
