---
system: md
component: "MD VDP DMA"
question: "What flag does register $17 bit 7 clear set, and what clears it besides a completed DMA?"
impact: medium
impact_note: the sequence crashes a console
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0104 — What register $17 bit 7 clear sets, and what clears it

- System: `md`
- Component: MD VDP DMA
- Impact: **medium** — the sequence crashes a console; it is a hazard, not a no-op
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Writing the DMA source high byte (`$17`) with bit 7 clear sets a flag. What is that flag, which later operations does it change, and what clears it besides a DMA that actually runs? Kabuto found that a later VRAM address command while the flag is set crashed the console he measured.

## Why it matters

Homebrew that sets the DMA source in the order the manual suggests can take this path. Treating the write as a pure address load hides a crash. Treating every such write as fatal is also wrong if a completed DMA, or some other event, clears the flag first.

## What the references say

- **crates/top-vdp/src/lib.rs, register $17** — "Writing `$17` with bit 7 clear sets a flag that Kabuto found is cleared only by a DMA actually running. A later VRAM address command while the flag is set crashed the console he measured." Confidence: `hw-measured`, one author, one board generation. "The flag's exact reset conditions beyond 'a DMA clears it' are" open.
- **crates/top-vdp/src/lib.rs, new unknowns item 6** — The question left open is the identity of the flag and every clear condition other than a completed DMA. No second source is cited.

## How it could be settled

A self-measuring ROM that writes `$17` with bit 7 clear, then tries a VRAM address command, a CRAM command, a data-port write, and a DMA, each in its own run with a heartbeat in save RAM so a crash is recorded as "did not return" rather than as a lost log. Run on the MD1 class Kabuto used, then on one later board. Do not discover the crash by hanging the only console without the heartbeat.

## Current implementation choice

A write to `$17` with bit 7 clear arms the flag. An accepted DMA beat clears it.
If a VRAM command encounters the flag while DMA is idle, the MD composition
records the control-port effect timestamp and emits a video observation to
an active observer. Execution continues in both default and strict mode
(prior discussion, F3). The board-specific crash and other clear conditions remain open.
