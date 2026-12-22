---
system: md
component: "MD VDP DMA fill"
question: "Which byte or word does a CRAM or VSRAM DMA fill write after the first beat?"
impact: medium
impact_note: "the two accurate cores pick different FIFO slots"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0101 — Which word CRAM and VSRAM DMA fill writes

- System: `md`
- Component: MD VDP DMA fill
- Impact: **medium** — a fill can use a word left by an earlier FIFO write
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a DMA fill aimed at CRAM or VSRAM, which word does the VDP write on the
generated beats, and does auto-increment affect its selection?

## Why it matters

A fill that uses the wrong FIFO word can write the wrong colours or vertical
scroll values. A VRAM-only test misses this behavior.

## What the references say

- BlastEm writes the original CPU word as a normal FIFO entry. From the first
  generated CRAM/VSRAM beat onward it reads the residual word at the FIFO ring's
  next-push index. Auto-increment changes the destination address. Confidence
  is `single-source (BlastEm)`.
- Upstream ares latches the next FIFO position's word when a CRAM/VSRAM entry
  retires, and uses that latch for the generated beats. Confidence is
  `single-source (ares)` for that comparison.
- The VDP fill contract (`crates/top-vdp/src/ports.rs`) cites both pinned revisions
  and their line ranges. The spec review
  identifies the Nemesis FIFO ROM as a hardware oracle.

## How it could be settled

Nemesis's VDP FIFO Testing ROM, on hardware, scored for the fill byte lane and for the CRAM/VSRAM pattern source (the VDP spec's test table, census §2.1). A self-measuring ROM that programs a fill, steps the FIFO, and dumps CRAM and VSRAM into save RAM is the same experiment if that ROM is not in hand. Record whether the auto-increment changes the pattern.

## Current implementation choice

Adopt the BlastEm contract (`crates/top-vdp/src/ports.rs`) under the 2026-12-09
[CLEAN-ROOM rule](../process/CLEAN-ROOM.md). The initiating FIFO entry writes
its own word. Every generated CRAM/VSRAM beat uses the full residual word at
the next-push index. Tower implements the contract since reference 688 (prior discussion).
Console confirmation of word selection remains open.
