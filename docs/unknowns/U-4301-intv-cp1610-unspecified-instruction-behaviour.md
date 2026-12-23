---
system: intv
component: "CP1610"
question: "What does the CP1610 do where the manual is silent: flags after two-position shifts, a double-byte prefix before an instruction that is not a memory read, resumption from halt, the SIN and TCI instructions?"
impact: medium
impact_note: "processor edge cases; no known title depends on them"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4301 — CP1610: cp1610 unspecified instruction behaviour

- **Question** — What does the CP1610 do where the manual is silent: flags after two-position shifts, a double-byte prefix before an instruction that is not a memory read, resumption from halt, the SIN and TCI instructions?
- **Why it matters** — Processor edge cases; no known title depends on them.
- **What the references say** — The General Instrument CP-1600 manual defines every instruction's main effect and cycle count. It does not state the Sign and Carry results of each two-position shift in full, the effect of the prefix on register instructions, or what SIN and TCI do without the external hardware they pulse (official for what is stated, silent on the rest).
- **How it could be settled** — Single-step these cases on a CP1610 with a logic analyser on the bus phase lines, or compare against the reference emulator and a hardware-description core.
- **Current implementation choice** — Follow the manual literally. The prefix is cleared by any following instruction. SIN and TCI are no-operations with the manual's cycle counts. Halt ends on reset only.
