---
system: pce
component: "Populous RAM size and aliases"
question: "How much independent SRAM is on the retail HuCard, and which of pages 40–5F select it?"
impact: medium
---
# U-1645 — Populous RAM size and aliases

## Question

How much independent SRAM is on the retail HuCard, and which of pages 40–5F select it?

## Why it matters

Changes scratch RAM aliasing and whether the same address supplies ROM or SRAM.

## What the references say

Nicole Express reports an 8 KiB part and no battery (hardware inspection). Mesen2 models 32 KiB repeated through 40–5F. Mednafen pce and MAME map 32 KiB only in 40–43. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Use a real card on an instrumented bus and sweep 40–5F with distinguishable write patterns. Read back each page and capture the card SRAM select and address lines.

## Current implementation choice

Use Mesen2 decode and volatile 32 KiB with four-page mirroring; no battery storage.
