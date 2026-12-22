---
system: 32x
component: "32X framebuffer / FEN-PEN"
question: "When software accesses the 32X framebuffer while FEN (or the packed-pixel/RLE PEN window) is busy, does hardware stall the requesting CPU, reject t..."
impact: high
impact_note: renderer correctness during line fill
---
# U-0050 — Framebuffer access while FEN/PEN is busy: stall, reject, or accept

- System: `32x`
- Component: 32X framebuffer / FEN-PEN
- Impact: **high** — renderer correctness during line fill
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When software accesses the 32X framebuffer while FEN (or the packed-pixel/RLE PEN window) is busy, does hardware stall the requesting CPU, reject the access, or accept it — per CPU (68K, master SH-2, slave SH-2) and mode?

## Why it matters

ares currently rejects such accesses with logging and an open '// wait instead?' question, while official material describes stall/wait behaviour. Renderers that stream into the framebuffer during autofill get different data (or different timing) per choice. The related palette/PEN 1-microsecond window rule is official but its interaction with CPU accesses is untested.

## What the references say

- **docs/research/known-bugs.md, Open hardware questions and row 32X-017** — 'Are 32X framebuffer accesses during FEN/PEN delayed, rejected, or accepted in particular CPU and mode combinations? The ares change records a blocking approximation' (ares prior discussion, `single-source` approximation).
- **docs/research/emulator-census.md, §3.2 item 3** — ares returns open data on SH-2 framebuffer read when FEN=1 with '// wait instead?' (`bus-internal.cpp:25`); official docs describe stall/wait behaviour.
- **docs/research/sh2-deep-dive.md, §7.2 (corrected in R121)** — palette packed/RLE access must complete before the last 1 µs before PEN falls; an access in that last 1 µs is not guaranteed for either read data or the written value. A PEN=0 access waits until PEN=1 (`official`, MAR-32-R4 p. 85 item 5, pp. 37, 44).

## How it could be settled

Self-measuring ROM (E1.7): trigger autofill, then issue framebuffer reads/writes from each CPU at swept offsets into the FEN/PEN window; log stall duration (FRT/HV) and data integrity per attempt into save RAM. Covers packed-pixel, direct and RLE modes. This measurement also feeds the strict-mode lint rule for FB access while busy (ROADMAP E13.4).

## Current implementation choice

The serial VDP qualifies ownership before availability. Palette accesses
in packed/RLE wait for PEN. In direct and blank modes the model returns PEN
high. It reports U-0050 on frame-control reads, since both PEN readback and
the placement of the refresh FEN pulse remain uncertain. FEN includes
autofill busy. SH draw accesses wait for a fill to end. Access to CRAM in the
closing margin produces a U-0050 observation. The status model has no
measured refresh pulse phase.

Strict mode selects reads that sample the PEN bit in direct or blank mode. Inspect retains all U-0050 observations.
