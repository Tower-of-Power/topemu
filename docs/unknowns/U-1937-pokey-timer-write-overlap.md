---
system: a5200 / a7800
component: "POKEY Timer writes"
question: "How do live clock and link changes interact with borrows and STIMER?"
impact: high
impact_note: "timer IRQ and audio phase"
---
# U-1937 — POKEY timer writes around an in-flight borrow

**Question** — How does a live fast/slow or link-mux change interact with a
borrow that has entered propagation? Which reload wins with closely spaced
STIMER strobes on real parts?

**Why it matters** — A one-clock discrepancy changes the first audio sample
or IRQ and can leave paired timers at the wrong phase for an entire note.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.105 and 108–110 gives paired reload and STIMER deadlines. The prose
uses cycle 9 for the first combined reload at zero, while figure 8 marks
cycle 9 as the last admissible AUDF write. Altirra 4.40
`src/ATAudio/source/pokey.cpp:1659–1692,1811–1946,2671–2714,4022–4050`
preserves phase at mode changes but calls out an unhandled slow tick
during borrow. Atari800 c85992c7 `src/pokey.c:352–356,663–804`
uses period scheduling (single-source details and consensus steady periods).

**How it could be settled** — Sweep AUDCTL, AUDF and STIMER writes over
single and linked underflows and log IRQST plus both audio pulse trains.
Include the slow prescaler edge during a fast-to-slow transition.

**Current implementation choice** — Use the Altirra reload and preemption
deadlines. Preserve active count and pending borrow when changing the
mux, with future visits using the current source.
