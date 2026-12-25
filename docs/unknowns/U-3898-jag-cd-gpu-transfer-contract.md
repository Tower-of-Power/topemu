---
system: jag
component: "CD BIOS data transfer"
question: "How do the three CD BIOS interrupt routines differ in timing and register use, and do titles depend on it?"
impact: medium
impact_note: "an open interrupt routine must fit titles that share the GPU"
filed_from: "[Open CD BIOS](../../firmware/jag-open-cd/README.md) (issue #2338)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3898 — CD BIOS interrupt routines and titles that share the GPU

- **Question** — How do the three CD BIOS interrupt routines differ in timing and register use, and do titles depend on it?
- **Why it matters** — The open CD BIOS needs its own interrupt code in the same block sizes. A title that shares the GPU with it can depend on more than the documented registers.
- **What the references say** — The division of work is answered: the BIOS writes the vector, the enable in `G_FLAGS`, `JINTCTRL` and the `BUTCH` enables, and the title supplies a running GPU program and R31. The [module](../../crates/top-core/src/jag/cd_bios.rs) describes the data path of `CD_init`, `CD_initf` and `CD_initm` in revision 4.05 (`CD_initf` saves no registers and bursts 8 longs through R18–R31; `CD_initm` masks bit `D2` on each pointer increment for circular wrapping). The manual gives about 54 µs of latency at double speed.
- **How it could be settled** — Compare transfers under the stock and open CD BIOS on discs identified by hash to verify whether any title depends on undocumented timing or register state.
- **Current implementation choice** — The open CD BIOS implements `CD_init` (216 bytes, clobbers bank-0 R28–R31), `CD_initf` (212 bytes, clobbers bank-0 R18–R31) and `CD_initm` (328 bytes, clobbers bank-0 R28–R31, marker search plus circular buffer) within their documented block sizes.
