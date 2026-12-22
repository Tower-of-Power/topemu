---
system: lynx
component: "Suzy register reset"
question: "Which sprite words, remapped pens and math sign latches have repeatable power-on or warm-reset values on each board?"
impact: medium
impact_note: "Power-up register array, pen table and sign latches"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2230 — Power-up register array, pen table and sign latches

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which sprite words, remapped pens and math sign latches have repeatable power-on or warm-reset values on each board?

## Why it matters

Code that reuses size, palette or a partial signed operand before initializing it can expose power-up choices.

## What the references say

The period Hardware Addresses appendix leaves the sprite array undefined. Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy.cpp:314–325) resets the word array and sign latches to zero and initializes an identity pen table. Holani (7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338, src/suzy/registers.rs:131–160) initializes math words to all ones and size offsets to $007F.

## How it could be settled

On cold power-up and warm reset, run a probe before the usual initialization, reading both word windows. Draw one SCB with pen and size reload disabled and exercise a partial signed operand. Repeat across boards and power-off durations.

## Current implementation choice

Use Gearlynx's zeroed state and identity pen table. Treat unspecified power-on values as reference defaults pending measurement.
