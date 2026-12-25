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
  3. How a halt ends. Both emulators stop the emulation. The manual says the instruction after `HLT` still runs and the control start input resumes.
  4. `SWAP` by two. The manual says the register returns to its original form; the wiki and both emulators copy the low byte into both.
  5. The extra cycle for writing R6 or R7. The manual, the wiki and MAME charge it to `MOVR` only, the reference emulator to every such operation.
- **How it could be settled** — Single-step these cases on a CP1610 with a logic analyser on the bus phase lines.
- **Current implementation choice** — The fourth jump code changes nothing. SIN and TCI are no-operations with the manual's cycle counts. Halt acts at once and ends on reset only. `SWAP` by two copies the low byte. Only `MOVR` pays the extra cycle. The prefix is cleared by any following instruction.
