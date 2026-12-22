---
system: a5200 / a7800
component: "POKEY Prescaler phase"
question: "Which edge reaches each consumer following a short INIT?"
impact: medium
impact_note: slow timer, key and pot alignment
---
# U-1936 — POKEY prescaler phase after INIT

**Question** — Which phase reaches each consumer following a short INIT, and
what is the chip edge versus bus-visible edge for the first slow timer IRQ?

**Why it matters** — Raster-synchronized audio, keyboard polling and timer
IRQ scheduling depend on the first internal ÷28 and ÷114 edges.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.103–104 gives first visible timer flags 24 and 83 cycles after INIT exit for
zero unlinked periods (single-source hardware report). Altirra 4.40
`src/ATAudio/source/pokey.cpp:2862–2884,1948–2004` starts its counter
visits after 22 and 81 clocks and adds a three-clock borrow, yielding 25
and 84 in its scheduler. MAME 83e7f7b5
`src/devices/sound/pokey.cpp:624–656,1130–1152` uses prescaler rolls at
28 and 114 (single-source for each model).

**How it could be settled** — Sweep INIT length and the write position
relative to all three clocks. Capture IRQST sampling, /IRQ and a timer-fed
audio edge together and repeat for both prescalers.

**Current implementation choice** — Follow the explicit Altirra 4.40 tap
phases after every INIT exit. Keep the two slow phases independent of
STIMER and AUDCTL.
