---
system: gba
component: "Video memory"
question: "Which value and port contention does the bitmap VRAM hole expose, and what changes in reserved display modes 6/7?"
impact: medium
impact_note: "Deliberate VRAM probes and unusual raster code can observe both outcomes."
---
# U-2610 — Video memory

**Question.** Which value and port contention does the bitmap VRAM hole expose, and what
changes in reserved display modes 6/7?

**Why it matters.** Deliberate VRAM probes and unusual raster code can observe both
outcomes.

**What the references say.** NanoBoyAdvance returns zero and selects the OBJ port for the
hole. GBATEK documents the VRAM mirror and ordinary bitmap split. See the [board
header](../../crates/top-core/src/gba/board.rs) for pinned line citations and the confidence
of the baseline.

**How it could be settled.** Sweep reads and writes across 06017FFE–0601C000 in each mode
with known residue and timed visible-line and forced-blank probes.

**Current implementation choice.** Use the reference zero/ignored hole and its mode >=3 port
boundary.
