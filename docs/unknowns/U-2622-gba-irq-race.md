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

One public fixture differs from us: row #3 of hw-test `archive/irq/cancel-irq-ie` expects an
IRQ when IE is cleared three NOPs after the timer starts, and none after four. We take none in
either row and agree on the other seven. Its siblings for IF and IME agree completely.

Row `HALTCNT CPUSET DMA` of hw-test `haltcnt` reads 4153 on our core and expects 4154; the other
five rows agree. The CPU sleeps in the middle of a branch there, and the wake seems to take one
clock more than from an instruction boundary. No reference explains that clock.

The `H-blank bit start` test of mgba-emu's suite also differs: two HBlank interrupts taken from
HALT lie 04D3 clocks apart on our core and 04D0, one line, on hardware. Which of the two
wakes is off is not known. Its later rows poll DISPSTAT from that point and shift with it.

**How it could be settled.** Acknowledge IF on each cycle around an artificial timer event,
sampling readback and exception entry with independently varied IE, IME and CPSR.I.

**Current implementation choice.** Use the reference pending operations and propagation
delays.
