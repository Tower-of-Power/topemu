---
system: md
component: "MD VDP DMA"
question: "What does a read-code DMA, or a copy aimed at CRAM or VSRAM, actually do?"
impact: low
impact_note: a successful result is not defined
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0111 — DMA whose code is a read, or a copy aimed at CRAM or VSRAM

- System: `md`
- Component: MD VDP DMA
- Impact: **low** — a successful result is not defined; conforming software does not take this path
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What happens on a DMA whose command code is a read, and on a DMA copy aimed at CRAM or VSRAM? Kabuto's notes are not stable between "crashes" and "does nothing". CD4's other effects, beyond destination select, are [U-0116](U-0116-md-vdp-cd4-beyond-destination.md).

## Why it matters

BlastEm leaves a TODO for "CD bit 4 clear during copy" and for a DMA whose code is not a write. An emulator that completes the operation writes VRAM, CRAM, or VSRAM that software did not ask to write. An emulator that always locks up will fail a test that only sees a no-op. The spec refuses to define a successful read-DMA.

## What the references say

- **crates/top-vdp/src/lib.rs, DMA copy** — "Copy is a VRAM operation. A copy aimed at CRAM or VSRAM is not defined." Confidence: `unknown`.
- **Same spec** — "A VRAM *read* code with CD5 set can start a DMA. Kabuto: it sometimes crashes and sometimes does not, depending on timing. Do not define a successful read-DMA." Confidence: `hw-measured` only for "unstable" (one author). The outcome as a function of timing is `unknown`.
- **crates/top-vdp/src/lib.rs, new unknowns item 13** — BlastEm's TODOs are the core side of the same gap. No second hardware source is cited.

## How it could be settled

A self-measuring ROM with a heartbeat in save RAM: arm a read-code DMA and a CRAM-targeted copy, each at several points in the line, and record whether the machine returned, whether VRAM/CRAM/VSRAM changed, and the status byte. Kabuto's "sometimes" means one phase is not enough. Nemesis's FIFO ROM is the oracle if it already contains these cases.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, DMA copy and read-code DMA): do not define a successful read-DMA. Do not define a successful copy to CRAM or VSRAM. Do not invent a clean no-op either.
