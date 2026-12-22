---
system: ngp
component: "Interrupt latch readback"
question: "What survives INT0 acknowledgement with a held level, and do priority bits read back?"
impact: medium
impact_note: duplicate wake or lost alarm
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1313 · Interrupt latch readback

**Question.** What survives INT0 acknowledgement with a held level, and do priority
bits read back?

**Why it matters.** Medium — duplicate wake or lost alarm.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 17–22, 184 defines W0C requests and write-only levels. [2] preserves
a held level at acceptance and returns zero levels. [3] clears at service and returns
levels. Neither settles the physical reassertion delay.

**How it could be settled.** Use an alarm with high-level INT0. Read $70 inside the
ISR, clear while the source remains asserted and sample again before and after
disarming. Repeat in edge mode and vary programmed priority.

**Current implementation choice.** Single-source (ares) [2], keep a held
level pending at acceptance, honor explicit clear and return zero for level fields.

**Level-mode INT0 falling edge (MCU1).** In level mode a falling INT0 line clears its pending bit. Provisional.
