---
system: pcfx
component: "Bit-string search match and boundary state"
question: "Do empty, exhausted and word-edge searches use the same r27–r30 update rules across retail lots and across interrupt boundaries?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1706 — Bit-string search match and boundary state

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Do empty, exhausted and word-edge searches use the same r27–r30 update rules across retail lots and across interrupt boundaries?

## Why it matters

The output cursor becomes input to repeated search and can skip or repeat a match.

## What the references say

NEC's search chapter describes the position before a match and an empty-search rule (official). Mednafen leaves the matching bit in length and has a distinct descending word-advance condition (single-source). FE_game hwtest4 page 1(b) logged the cursor after the match and consumed length for upward and downward found cases (hw-measured).

## How it could be settled

Sweep match offsets 0, 1, 30 and 31, lengths 0, 1 and over two words, unaligned register inputs, and interrupts after each complete source word.

## Current implementation choice

Use the measured post-match cursor and count, natural word stepping, and NEC's empty-search preservation in §6.
