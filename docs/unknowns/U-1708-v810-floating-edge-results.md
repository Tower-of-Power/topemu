---
system: pcfx
component: "Floating-point edge encodings and flags"
question: "How does silicon encode underflow and overflow at rounding boundaries, propagate signed zero, and set sticky status on trap and conversion combinations?"
impact: high
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1708 — Floating-point edge encodings and flags

- System — `pcfx`
- Impact — high
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

How does silicon encode underflow and overflow at rounding boundaries, propagate signed zero, and set sticky status on trap and conversion combinations?

## Why it matters

The integer soft-float must match bit-level results and the saved EIPSW.

## What the references say

NEC §5.3 describes exceptions and the corrected overflow exponent, but describes denormal output in DIVF.S (official). Mednafen always flushes tiny results to signed zero with FUD/FPR and wraps overflow by 192 (single-source). FE_game page 13 measured selected operation and trap-path timings, not the full edge matrix.

## How it could be settled

Run table-driven operands spanning minimum normal, exact tiny, largest normal, halfway conversion ties, signed zeros and reserved inputs. Log destination bits, PSW, EIPSW and ECR.

## Current implementation choice

Use §7's reference integer semantics, normalized rounding, result-kill rules and trap priority.
