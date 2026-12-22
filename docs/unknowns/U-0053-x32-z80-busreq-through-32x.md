---
system: 32x
component: "Z80 bus with 32X attached"
question: "With the 32X enabled, does the 68K-to-Z80 bus-request/acknowledge path behave exactly as on a bare Mega Drive, or does the 32X I/O mapping alter it?"
impact: medium
impact_note: "32X titles still use Z80 sound drivers"
---
# U-0053 — 68K-to-Z80 bus request behaviour with the 32X attached

- System: `32x`
- Component: Z80 bus with 32X attached
- Impact: **medium** — 32X titles still use Z80 sound drivers
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

With the 32X enabled, does the 68K-to-Z80 bus-request/acknowledge path behave exactly as on a bare Mega Drive, or does the 32X I/O mapping alter it?

## Why it matters

PicoDrive silently drops Z80 busreq/busack in 32X mode (prior discussion) while other cores preserve MD arbitration. Base-MD observations do not establish 32X behaviour, so neither preserving nor dropping is currently evidence-based for the combined machine.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 5** — PicoDrive drop (`irixxxx/picodrive#235`) vs ares/jgenesis/BlastEm preservation (`official` vs bug, unresolved for the 32X mapping).
- **docs/research/known-bugs.md, row 32X-001** — 'With 32X enabled, the register write can be lost through the 32X I/O mapping. Base MD observations do not establish 32X behavior' (`single-source`).

## How it could be settled

Self-measuring ROM (E1.7): with 32X enabled, run the standard Z80 bus-request handshake probes (request, acknowledge timing, RAM access while held) and store timings in save RAM; compare byte-for-byte with the same ROM on a bare MD. The bare-MD half reuses the MD arbiter probe.

## Current implementation choice

The live adapter keeps the MD arbitration sequence and reports each originating BUSREQ transition independently of RESET. Receiving-side filtering remains unknown.
