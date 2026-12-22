---
system: pcfx
component: "Bit-string transfer overlap and write checkpoints"
question: "What exact read/latch/write order does silicon use for overlapping strings, and which word or beat boundaries can commit progress before IRQ?"
impact: high
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1707 — Bit-string transfer overlap and write checkpoints

- System — `pcfx`
- Impact — high
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

What exact read/latch/write order does silicon use for overlapping strings, and which word or beat boundaries can commit progress before IRQ?

## Why it matters

An incorrect restart can duplicate a peripheral write or change the value of an overlapping move.

## What the references say

NEC describes resumable progress and timing by alignment (official). Mednafen uses source/destination word latches and a post-store yield (single-source). FE_game hwtest4 page 1 establishes loop costs and supports omission of full destination reads for MOVBSU, without capturing overlap/IRQ bus edges.

## How it could be settled

Instrument a two-word overlap in both directions and stagger an interrupt before, during and after a destination word write on both bus widths. Read the work registers and log committed strobes.

## Current implementation choice

Use §6's streaming latch/commit rule and explicit cursor checkpoint. Suppress full-word destination reads for MOVBSU/NOTBSU and keep the reference beat charges.
