---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "What does a BupChip script do when it reaches a loop end while the newest entry of its stack is a call?"
impact: low
impact_note: "Only a malformed script, with a loop end that has no loop start inside the called part, can reach it."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3865 — BupChip loop end inside a call

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **low**

## Question

What does a BupChip script do when it reaches a loop end while the newest entry of its stack is a call?

## Why it matters

Loops and calls share one stack. A loop end without its own loop start inside a called part finds the call's entry. The song can then return, repeat or stop.

## What the references say

- The [specification](../../crates/top-a7800/src/bupchip/mod.rs) (§9 items 1 and 2) gives a call entry the count −128 and says that a negative count repeats for ever. It does not describe a loop end that finds such an entry.
- No source that the specification cites states this case.

## How it could be settled

On a cartridge or with the author's tools, play a song whose called part ends with a loop end instead of a return, and record the output.

## Current implementation choice

Loop end reads the count −128 as "for ever" and jumps to the return position. The entry stays on the stack. This follows from the two rules above.
