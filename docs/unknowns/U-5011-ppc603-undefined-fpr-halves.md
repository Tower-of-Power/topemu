---
system: pippin
component: "PowerPC 603 core"
question: "What does the 603 leave in the upper half of frD after mffs, fctiw and fctiwz, and in FPRF after the last two?"
impact: low
impact_note: "software that stores the whole register and reads the upper word"
filed_from: "[PowerPC 603 floating-point unit](../../crates/top-ppc/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5011 — Undefined register halves after mffs and fctiw

- **Question** — What does the 603 leave in the upper half of frD after mffs, fctiw and fctiwz, and in FPRF after the last two?
- **Why it matters** — Software that stores the whole register and reads the upper word.
- **What the references say** — The architecture calls both undefined. DingusPPC writes 0xFFF80000 in the upper half after all three for every model but the 601. A test program validated on a 750CL-compatible processor finds the same after fctiw and fctiwz, except 0xFFF80001 when the operand is -0; it does not check mffs or FPRF.
- **How it could be settled** — A hardware test on a 603, or a cited emulator source for this processor.
- **Current implementation choice** — The upper half is 0xFFF80000, also for an operand of -0. FPRF keeps its value.
