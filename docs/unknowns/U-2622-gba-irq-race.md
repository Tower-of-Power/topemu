---
system: gba
component: "IRQ request race"
question: "Which simultaneous set/acknowledge wins, and which short IRQ pulses reach the pipeline?"
impact: medium
impact_note: "Interrupt handlers can lose a source or take a late exception."
---
# U-2622 — IRQ request race

**Question.** Which simultaneous set/acknowledge wins, and which short IRQ pulses reach the
pipeline?

**Why it matters.** Interrupt handlers can lose a source or take a late exception.

**What the references say.** NanoBoyAdvance sequences pending requests and writes by event
dispatch and explicitly leaves hardware tie priority open. See the [irq
header](../../crates/top-core/src/gba/irq.rs) for pinned line citations and the confidence
of the baseline.

**How it could be settled.** Acknowledge IF on each cycle around an artificial timer event,
sampling readback and exception entry with independently varied IE, IME and CPSR.I.

**Current implementation choice.** Use the reference pending operations and propagation
delays.
