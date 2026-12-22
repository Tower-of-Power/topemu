---
system: 32x
component: "Cartridge adapter"
question: "Do MD periodic refresh or adapter CM refresh cycles delay a 68000 access at $880000–$9FFFFF, and at which phase?"
impact: medium
impact_note: "changes cartridge occupancy and the first grant to a simultaneous SH-2 request"
---
# U-0323 — Refresh waits on the 32X high cartridge windows

- System: `32x`
- Component: cartridge adapter
- Impact: medium — changes cartridge occupancy and the first grant to a simultaneous SH-2 request

## Question

Do MD periodic refresh or adapter CM refresh cycles delay a 68000 access at $880000–$9FFFFF, and at which phase?

## Why it matters

A periodic wait changes cartridge occupancy and the first grant to a simultaneous SH requester.

## What the references say

The [MD bus spec](../../crates/top-core/src/md/board.rs) scopes the native refresh window below $800000 (see U-0005). The [32X register table](../../crates/top-core/src/x32/mod.rs) documents CM at $A1511A (R4, official). The mapping of those refresh sources to high-window waits is unknown.

## How it could be settled

Sweep identical high-window reads from work RAM relative to refresh on a named board, comparing native reads and both CM settings with /CS and DTACK timing captured.

## Current implementation choice

The live arbiter retains the native MD address for refresh qualification. Inspect reports high-window accesses with the MD bus address and the CM register output. Strict runs identify this unknown. No additional high-window wait has been measured.
