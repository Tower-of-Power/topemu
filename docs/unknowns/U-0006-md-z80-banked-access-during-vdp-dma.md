---
system: md
component: "Z80 / VDP DMA"
question: "What happens to a Z80 banked-window access to 68K space while VDP DMA holds the 68K bus: stall, loss, or delayed completion, and for how long?"
impact: medium
impact_note: "sound drivers racing DMA are a homebrew staple"
---
# U-0006 — Z80 banked 68K access while VDP DMA holds the bus

- System: `md`
- Component: Z80 / VDP DMA
- Impact: **medium** — sound drivers racing DMA are a homebrew staple
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What happens to a Z80 banked-window access to 68K space while VDP DMA holds the 68K bus: stall, loss, or delayed completion, and for how long?

## Why it matters

Z80 sample/FM drivers that touch the bank window during large VRAM DMA transfers are common in homebrew; the outcome decides whether audio glitches on hardware match the emulator.

## What the references say

- **docs/research/reviews/stack-review-fable.md, §2.4** — explicitly named as 'one unknown to file'; no emulator behaviour is cited as evidence (`unknown`).
- **docs/research/docs-census.md, §12 (bus arbiter row)** — arbiter/DMA interplay is `partial` at best (SpritesMind t=2470 'Z80 and DMA', `single-source`).

## How it could be settled

Self-measuring ROM (E1.7): start a long VDP DMA, have the Z80 perform banked reads/writes at swept phases, log completion order and data integrity via the HV counter into save RAM. Compare MD1 and MD2 arbiters.

## Current implementation choice

the access waits. The DMA hold in `crates/top-core/src/md/scheduler.rs` (`hold_main`) keeps the main bus, and a pending Z80 bank access completes once after the release. The reported corruption is not modelled, and no hack is registered.
