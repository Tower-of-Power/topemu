---
system: pce
component: "Memory Base 128 trailer and identification"
question: "Exactly when do Memory Base 128 and Save-Kun restore downstream input after read and write, and how do their identification bits and upper-end addresses differ?"
impact: medium
---
# U-1649 — Memory Base 128 trailer and identification

## Question

Exactly when do Memory Base 128 and Save-Kun restore downstream input after read and write, and how do their identification bits and upper-end addresses differ?

## Why it matters

A single extra edge changes when game controller scanning resumes. The bits also matter to probing and partial-length transfers.

## What the references say

PCE Controller Info documents three common tail bits plus two for write, and Save-Kun spare lines low. Geargrafx counts four common rising edges plus three for write with 128 KiB wrap. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Capture NEC and Koei units with a known downstream pad and vary the trailer length, identification input and transfers crossing the final byte.

## Current implementation choice

Use Geargrafx clock counts, wrapping and D2 echo, with D3 and D1 low while active.
