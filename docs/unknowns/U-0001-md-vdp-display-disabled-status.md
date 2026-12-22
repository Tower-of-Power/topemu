---
system: md
component: "MD VDP status"
question: "What VBlank/status-bit transitions does the MD VDP actually produce while the display is disabled, on the same board and boot sequence?"
impact: high
impact_note: "boot-critical poll loops on MD and 32X"
---
# U-0001 — VDP status transitions with display disabled

- System: `md`
- Component: MD VDP status
- Impact: **high** — boot-critical poll loops on MD and 32X
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What VBlank/status-bit transitions does the MD VDP actually produce while the display is disabled, on the same board and boot sequence?

## Why it matters

Boot code that polls VDP status with the display off hangs or proceeds depending on this behaviour; the same poll gates 32X and CD32X startup paths (Alex Kidd 32X / Full Throttle 32X CD probes). Any MD homebrew that waits for VBlank before enabling the display depends on it.

## What the references say

- **docs/research/known-bugs.md, Open hardware questions** — MAME and ares disagree on a display-off VBlank poll; no pin-qualified physical reference was identified (`single-source`). Citation: archived project notes `sega-32x.md:1156-1170`; row 32X-019.
- **docs/research/reviews/stack-review-fable.md, R1** — records the same MAME/ares disagreement on a boot-critical status bit with display disabled (`[desk]`).
- **docs/research/known-bugs.md, row MD-001/MD-011 class** — VINT-pending visibility timing is separately tracked; this unknown is only the display-disabled case (`single-source`).
- **crates/top-vdp/src/lib.rs, status bit 3, and docs/research/reviews/spec-vdp-review-muse.md V-01** (added 2026-11-29) — Steady state is no longer the open half. ares (`io.cpp:157` at upstream `1875ec6`), BlastEm, Genesis Plus GX, and Exodus agree that bit 3 is set in vertical blank **or** while the display is disabled. Exodus attributes the force to hardware tests. The manual never says this. MAME was not re-read; the original MAME-versus-ares boot poll stays in the bullets above. What remains `unknown` is a mid-line toggle of register `$01` bit 6: ares latches off-to-on until the FIFO is empty and marks that wait precautionary; Genesis Plus GX applies it immediately. Confidence: the steady-state OR is `consensus` of the four cores plus Exodus's hardware-test comment. Mid-line timing is `unknown`.

- **Nuked-MD static, 2026-12-22 (issue #188; `crates/top-vdp/src/lib.rs` reference 22)** — in the netlist, status bit 3 is a gate of the register `$01` bit 6 latch and the vertical window. It has no other latch and no FIFO term, so a mid-line toggle shows at the next status read in both directions. Genesis Plus GX and BlastEm behave the same way; ares's wait for an empty FIFO is the outlier. Confidence: die analysis by static trace, not simulated.

## How it could be settled

Self-measuring ROM (ROADMAP E1.7 pattern): with display disabled from reset, poll the status register in a tight loop, timestamp each transition against the HV counter, and store the transition table in save RAM. Run on at least one MD1 and one MD2 board; compare against the MAME poll trace and the ares boot sequence. The VDP spec adds the mid-line half: toggle `$01` bit 6 in both directions and sample status against HV. Record whether off-to-on waits for an empty FIFO. No document is known to state the mid-line case, so the console run is the settling evidence.

## Current implementation choice

`crates/top-vdp/src/lib.rs`, status bit 3: the bit is set for the whole time the display is off, including active lines, and in vertical blank. It follows a mid-line change of register `$01` bit 6 immediately. This entry stays open for the console run.
