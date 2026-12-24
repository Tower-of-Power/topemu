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
- **What the references say** — The architecture calls both undefined. Later 32-bit parts are reported to write a fixed pattern in the upper half; no source for the 603 has been read.
- **How it could be settled** — A hardware test on a 603, or a cited emulator source for this processor.
- **Current implementation choice** — The upper half is zero and FPRF keeps its value.
