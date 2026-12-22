---
system: md
component: "MD VDP FIFO / DMA"
question: "Is the FIFO pop delay 2 or 3 slots, and the DMA preload 3 or 7?"
impact: high
impact_note: "every mid-line write and every DMA startup is timed by these delays"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0102 — FIFO pop delay and DMA startup delay

- System: `md`
- Component: MD VDP FIFO / DMA
- Impact: **high** — every mid-line write and every DMA startup is timed by these delays
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How many access slots after a 68000 write does the VDP pop the FIFO, 2 or 3? How many slots of DMA preload elapse before source reads run at the steady rate, 3 or 7? One measurement is expected to speak to both, because both are FIFO-to-slot relationships.

## Why it matters

A one-slot error moves direct-colour dots and the first word of a DMA relative to the raster. The slot *order* for the modes already enumerated is [U-0002](U-0002-md-vdp-slot-schedule-all-modes.md). This entry is only these two delays. The inactive-line refresh count, which changes how many source words fit, is [U-0114](U-0114-md-vdp-inactive-line-sixth-refresh.md).

## What the references say

- **crates/top-vdp/src/lib.rs, Divergences** — FIFO latency is 3 slots in BlastEm and 2 in ares. DMA startup is 3 slots in BlastEm, which that author's note says matches a FIFO wait-state test, versus a preload of 7 in ares, cited for direct-colour demos. Confidence: `single-source` on each number. Not adopted as `hw-measured`.
- **Same spec, DMA source phase** — ares prefetches the source word on non-refresh slots and pops the FIFO on external slots. BlastEm's active line calls the source read with a sentinel that skips the post-refresh block; its inactive line does not. "The phase under the 2-versus-3 pop latency is what a direct-colour capture has to separate."
- **docs/research/reviews/spec-vdp-review-muse.md** — Lists FIFO 2-versus-3 and DMA preload 3-versus-7 as true divergences. No test ROM was executed.

## How it could be settled

Nemesis's VDP FIFO Testing ROM on hardware, against the spec's slot tables. The spec's test table says one FIFO ROM pass covers full/empty timing, read prefetch, and DMA startup. A test that encodes BlastEm's 3 or ares's 7 must stay tagged `single-source` until that ROM agrees.

For a second capture, turn display off at the end of an active line and
start a 32-word CRAM transfer with distinguishable colours. Record the
first and last dots relative to sync and the display-enable writes. Repeat
with a Word RAM source and a work RAM source. This separates initial
alignment from steady throughput and from the border-force interval.

## Current implementation choice

[VDP ports](../../crates/top-vdp/src/ports.rs) use a three-slot startup
counter and a three-slot FIFO delay. Both remain provisional. The
shared MD fast DMA contract
changes the interval between reads without retuning either counter.

A local replay of disc SHA-1 `ba2538babe595162556e68d562635d2b6248d894`
shows palette dots on active row 213 in both CD schedulers during a
display-off palette reload. The row is below the playfield but precedes
vertical blank. The corrected transfer rate changes the dot spacing.
The expected positions on a console remain unverified. Keep the
ordinary blanking rules (`crates/top-vdp/src/ports/render.rs`)
pending capture.

Spec interim (`crates/top-vdp/src/lib.rs`, test expectations): neither delay is the default fact. Do not tag a test that hard-codes 3 or 7 as `hw-measured`. The source-read phase stays on the non-refresh slots; the pop latency on top of that phase is the open number.
