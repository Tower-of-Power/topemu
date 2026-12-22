---
system: a7800
component: "SALLY clock phase after DMA"
question: "Which clock phase resumes after DMA near slow I/O, WSYNC or DLI?"
impact: medium
impact_note: "The first resumed access may land on a different pixel or input level."
filed_from: "[Atari 7800 SALLY clock specification](../../crates/top-6502/src/lib.rs) (issue #569)"
---
# U-1803 — 7800 clock phase at DMA release

**Question** — Which phase is present at the first resumed CPU access after a DMA hold that starts or ends next to slow I/O, and how does that phase interact with WSYNC and a DLI?

**Why it matters** — The first resumed access may land on a different pixel or observe a different input or interrupt level. NTSC and PAL both have a half-fast-cycle remainder per scanline.

**What the references say** — The [SALLY clock specification](../../crates/top-6502/src/lib.rs) cites the guide's alignment budget and its DLI timing \[37]. A7800 computes a whole-fast-cycle deadline, or a line trigger on overrun, and issues its NMI in the DMA callback \[39]. MiSTer keeps the external clock pulses running while the processor is halted and derives release with a fitted handoff circuit \[41]. The [MARIA specification](../../crates/top-maria/src/lib.rs) tracks physical DLI timing and WSYNC separately in U-1812 and U-1815.

**How it could be settled** — Probe PHI0, PHI2, HALT, RDY, NMI and the address bus with alternating fast and slow accesses across the DMA request and release. Repeat with and without WSYNC and with a DMA overrun on both line parities.

**Current implementation choice** — Carry the clock grid through the wait. Use the first eligible CPU boundary at or after the configured release, with DLI delivered at the MARIA wait deadline.
