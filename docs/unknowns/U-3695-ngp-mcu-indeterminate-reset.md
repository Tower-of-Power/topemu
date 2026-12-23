---
system: ngp
component: "TMP95C061 registers"
question: "What do the timer, capture, ADC result and ninth-bit registers that the manual leaves indeterminate hold after power-on?"
impact: low
impact_note: "software that uses them before it writes them"
filed_from: "[MCU specification](../../crates/top-core/src/ngp/mcu.rs) (issue #1919)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3695 — MCU registers with an indeterminate reset value

**Question.** What do these registers hold after power-on on the integrated part?

- TREG0 to TREG7, the timer compare registers.
- CAP1 to CAP4, the capture registers.
- ADREG0 to ADREG3, the ADC results.
- RB8 (bit 7 of SCnCR) and TB8 (bit 7 of SCnMOD).
- The timer flip-flops FF1 and FF3 to FF6. Our register map records no reset level for them.

**Why it matters.** Low. CAP, ADREG, RB8 and TB8 can be read back. A TREG value sets the first
match of a timer that starts before the register is written. FF3 drives the Z80 interrupt line, so
its first level decides which toggle gives the first rising edge. Software normally writes the
registers and sets the flip-flops with a TFFCR command first.

**What the references say.** The register map of the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs) marks the registers `x`, indeterminate, from
the manufacturer's manual (official [1] pp. 173–187 there). It gives no level for the flip-flops.
No console measurement is recorded.

**How it could be settled.** On hardware, read CAP, ADREG, SCnCR and SCnMOD before any write, after
a cold start and after a warm reset. For TREG and the flip-flops, start a timer without setting
them and measure the first interrupt and the first output edge.

**Current implementation choice.** All of them start at zero, a deterministic baseline and not a
hardware claim. ADREG therefore reads its six constant one bits with a zero result.
