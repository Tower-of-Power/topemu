---
system: a8
component: "External HALT"
question: "Do early 6502B CPU cards differ from SALLY at DMA or refresh boundaries?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
# U-3300 — Early Atari 400/800 HALT versus SALLY at subcycle boundaries

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Do the external clock and bus gates on a 6502B CPU card
produce any software-visible differences from a SALLY card when a DMA or
refresh slot meets a CPU write, RDY transition or interrupt edge?

**Why it matters** — An extra or delayed write can change visible graphics,
open-bus values or interrupt recognition in cycle-sensitive software.

**What the references say** — Atari's 400/800 Field Service Manual
(FD100001, ch. 4 CPU board and Fig. 5-14) describes the discrete clock,
HALT, R/W and address buffer circuitry (official). The Altirra Hardware
Reference Manual (2026-01-02, chs. 2–4) describes whole-cycle bus ownership.
Altirra 4.40 uses a single CPU and ANTIC arbitration path for the 400/800
without a CPU-card timing selection (single-source, see
`src/Altirra/source/constants.cpp:64–86` and
`src/Altirra/source/simulator.cpp:3344–3357`).

**How it could be settled** — Capture both CPU-card types during the same
display DMA and refresh pattern, sweeping CPU reads and writes across
the halt boundary. Capture the CPU clock, address enables, R/W, RDY and
interrupt lines along with the memory bus.

**Current implementation choice** — Use Altirra's whole-cycle arbitration
on both cards. ANTIC owns the slot and the pending CPU access resumes
when the bus returns to the CPU.
