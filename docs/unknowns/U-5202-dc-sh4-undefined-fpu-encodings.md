---
system: dc
component: "SH-4 decoder"
question: "What do undefined 0xFxxx instruction words do, with SR.FD clear and with SR.FD set, and what do the double-precision forms do with odd register numbers?"
impact: low
impact_note: "illegal-instruction paths; decoder completeness"
filed_from: "[SH-4 decode table](../../crates/top-sh7750/src/decode.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5202 — Undefined FPU encodings

- **Question** — Three related cases. (a) A word in the `0xF000–0xFFFF` range that no instruction defines, executed with SR.FD = 0: general illegal instruction, or something else? (b) The same word with SR.FD = 1: FPU disable or illegal instruction? (c) A double-precision arithmetic form (FPSCR.PR = 1) or FCNVSD, FCNVDS, FSCA with an odd register number, and the single-only forms (FIPR, FTRV, FMAC, FSRRA) executed with PR = 1.
- **Why it matters** — Mostly decoder correctness and what a debugger shows. Some programs probe for FPU presence through FD; compilers do not emit the odd-register forms on purpose.
- **What the references say** — The SH-4 Software Manual defines the general illegal instruction exception for undefined codes and guarantees only that `0xFFFD` stays undefined (*official*, high). It describes FPU disable for "FPU instructions" with FD set, without saying whether an undefined F-line word counts as one (*official* text, our reading: undecided). The instruction descriptions call the odd-register double forms and the wrong-precision forms undefined or prohibited without stating a result (*official*, high that no result is promised).
- **How it could be settled** — A hardware test that installs handlers for both exception codes and executes every undefined F-line pattern class with FD in both states, and the odd-register forms with a result dump.
- **Current implementation choice** — The table decodes undefined words to `Op::Illegal`, and gives FCNVSD, FCNVDS and FSCA the even-register mask so their odd forms are `Op::Illegal` too. The arithmetic forms accept any register number at decode; the engine must decide under this unknown. Nothing executes yet.
