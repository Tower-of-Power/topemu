---
system: gamecom
component: "SM85CPU semantics"
question: "Which flags does each SM85CPU instruction change, and are the byte orders and edge rules this core assumes correct?"
impact: high
impact_note: "every conditional branch depends on it"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4423 — Flag results and other inferred semantics

- **Question** — Which flags does each SM85CPU instruction change, and which reading is right where the sources disagree?
- **Why it matters** — A wrong flag rule or byte order breaks control flow silently.
- **What the references say** — The Sharp data sheets define the PS1 bits and give no flag table per instruction. The SM8521 data sheet (pp. 9, 13, 14, 20, 54) confirms big-endian words in both register file and memory, general registers overlapping RAM at `0000h..007Fh`, and bit addressing `b` using `R`, `n(r)` and `DAp` (`FF00h..FFFFh`). It also lists the `n(r)` indexed range as `0000h..00FFh` (pp. 9, 54), whereas MAME does not wrap `displacement + r` to eight bits. MAME (commit `43299ee947b3`) gives a rule for each instruction, worked out without a processor manual. Four of its rules conflict with the definition of V as signed overflow or with its own other rules: ADC, ADDW and ADCW compute V with the subtract formula; INC and INCW set V when the value wraps to zero, and DEC and DECW when it wraps from zero; the pre-decrement mode through a byte register uses the old pointer in the arithmetic and move forms and the new one in `5A` and `5B`; the general registers are a separate memory, which a program cannot reach by address, while the data book says that they are RAM.
- **How it could be settled** — The SM8500 series instruction manual, or instruction tests on a console.
- **Current implementation choice** — The MAME flag sets are used. V is signed overflow everywhere. Pre-decrement uses the new pointer. The registers are the RAM the data book describes. The register window is not wrapped when it passes `00FFh`, as in MAME.
