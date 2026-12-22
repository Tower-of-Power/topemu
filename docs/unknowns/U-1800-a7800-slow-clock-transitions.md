---
system: a7800
component: "SALLY slow-clock transitions"
question: "Which PHI2 half-periods stretch when entering or leaving a run of slow accesses?"
impact: medium
impact_note: "The phase of an I/O access affects beam-relative timing."
filed_from: "[Atari 7800 SALLY clock specification](../../crates/top-6502/src/lib.rs) (issue #569)"
---
# U-1800 — 7800 slow-clock transitions

**Question** — At fast-to-slow and slow-to-fast transitions, which PHI2 half-periods stretch on production NTSC and PAL boards?

**Why it matters** — Timing a light-gun poll or a write against a beam or DMA edge requires the phase of a single access, even if a longer loop has the right total duration.

**What the references say** — Numbered references are in the [SALLY clock specification](../../crates/top-6502/src/lib.rs). Atari and the sheet-50 summary give the steady-state 4/6-dot rates (period document and schematic analysis \[37]\[38]). MiSTer puts the extra high time on the selected access and the extra low time on the following access (single-source \[41]). js7800 accumulates the surcharge for base selects without placing edges. A7800 uses a whole-cycle adjustment on alternate TIA accesses with a light gun attached (source inspection \[39]\[42]).

**How it could be settled** — Capture master oscillator, PHI0, PHI2 and address selects for fast–slow–fast and fast–slow–slow–fast sequences in ROM, then repeat across a scanline wrap, on NTSC and PAL.

**Current implementation choice** — The profile assigns 8 or 12 master ticks at grant and splits them evenly between the two phases. Carry phase across scanlines.
