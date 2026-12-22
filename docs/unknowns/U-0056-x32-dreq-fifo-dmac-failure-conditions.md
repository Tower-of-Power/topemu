---
system: 32x
component: "SH-2 DMA / DREQ FIFO"
question: "Under what conditions does the 32X DREQ path drop or stall data: FIFO pressure, transfer width, CPU owner, startup state, boot medium (cart vs CD)?"
impact: high
impact_note: "CD-to-SH-2 streaming stands on this path"
---
# U-0056 — 32X DREQ FIFO/DMAC failure conditions

- System: `32x`
- Component: SH-2 DMA / DREQ FIFO
- Impact: **high** — CD-to-SH-2 streaming stands on this path
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Under what conditions does the 32X DREQ path drop or stall data: FIFO pressure, transfer width, CPU owner, startup state, boot medium (cart vs CD)?

## Why it matters

A current ares report shows a dropped FIFO payload with the SH-2 waiting forever, while a corrected Full Throttle workload streams successfully on a newer setup. Until the failure envelope is mapped, CD32X streaming code cannot tell its own bugs from emulator bugs.

## What the references say

- **docs/research/known-bugs.md, Open hardware questions and rows 32X-020, 32XCD-004/005/006** — dropped payload report (ares reference 2617, `single-source`); earlier CD streaming stall superseded by a working run after software fixes; Fusion-passing DMA that failed on the developer's console (`hw-measured` for 32XCD-006).
- **docs/research/sh2-deep-dive.md, §6.2** — DREQ recipes and restrictions `official` (MAR-32): FIFO-full checks every four words, auto-request prohibitions with PWM/H-interrupt VDP access; DREQ edge-vs-level confirmation incomplete.
- **docs/adr/0002-timebase-and-scheduling.md §4.1 and §14** (added 2026-11-29) — "Which targets answer open, and what readies them" is wider than this FIFO. The ADR points the 32X DREQ slice here: a target that neither stalls nor returns data is one of the failure conditions already asked. Other buses' open answers are not answered by a DREQ measurement. Confidence of the general rule: `unknown`.

## How it could be settled

Self-measuring DREQ ROM (E1.7): 68K-to-FIFO streams at swept widths/rates/owners from cart boot first, logging delivered-word counts and completion times into save RAM; the CD-boot variant follows once the cart envelope is known. Vary FIFO pressure deliberately past the four-word check boundary from the manual.

## Current implementation choice

The cartridge board model samples the request on the next SH clock on both receivers. It holds the request high until a pop, then samples low for one clock before presenting another ready word. The designated channel uses the SH7604 request qualifier. Strict mode reports U-0056 at the sampled pin edge, on a push against FULL and on an empty pop. The ordinary profile discards an overfill and returns zero on an empty pop. Pulse width, fan-out and those failure results still need a board measurement.
