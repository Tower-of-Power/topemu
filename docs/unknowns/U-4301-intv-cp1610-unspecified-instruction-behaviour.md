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
- **What the references say** — Settled since filing: the flags of every two-position shift (the implementation here and the reference emulator were written from different sources and agree). The prefix has no effect on direct mode and on stores in the reference emulator. Still open:
  1. The fourth interrupt code of a jump (both bits set): enables interrupts in the reference emulator, illegal in MAME.
  2. SIN and TCI. Both emulators treat them as no-operations.
  3. How a halt ends. Both emulators stop the emulation.
- **How it could be settled** — Single-step these cases on a CP1610 with a logic analyser on the bus phase lines.
- **Current implementation choice** — The fourth jump code changes nothing. SIN and TCI are no-operations with the manual's cycle counts. Halt ends on reset only. The prefix is cleared by any following instruction.
