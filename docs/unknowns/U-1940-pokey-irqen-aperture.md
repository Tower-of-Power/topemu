---
system: a5200 / a7800
component: "POKEY IRQ aperture"
question: "When do IRQEN writes qualify an event and change the IRQ pin?"
impact: high
impact_note: interrupt races and cycle probes
---
# U-1940 — POKEY IRQEN timing at source edges

**Question** — What is the relationship between IRQEN write timing, source
latching in IRQST and the /IRQ output edge on each chip revision?

**Why it matters** — Software can disable a source soon before its event,
poll IRQST directly or deliberately align an interrupt with another source.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.123–124 reports enable and disable deadlines of four and two cycles,
respectively, in its example, and 2–3 unhalted CPU clocks to acknowledge
(single-source hardware report). Altirra 4.40
`src/ATAudio/source/pokey.cpp:863–917,2741–2756,3773–3807` tests the
current enable at the timer event and immediately recomputes IRQ on
a write (single-source model).

**How it could be settled** — Use a direct register bus master to sweep
IRQEN relative to a timer borrow and capture the physical pin, IRQST
readback and independently the processor's IRQ sampling.

**Current implementation choice** — Adopt Altirra's event-time enable
and write-time acknowledgement. Expose a chip pin level to the CPU/board.
