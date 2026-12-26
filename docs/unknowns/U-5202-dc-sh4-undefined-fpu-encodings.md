---
system: dc
component: "SH-4 decoder"
question: "How does SH7091 handle unassigned F-prefix words other than FFFD and unsupported FPU operand or mode combinations?"
impact: low
impact_note: "illegal-instruction paths; decoder completeness"
filed_from: "[SH-4 decode table](../../crates/top-sh7750/src/decode.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5202 — Undefined FPU encodings

- **Question** — What happens to the 305 unmatched F-prefix words other than `0xFFFD` with SR.FD clear or set? What does the part do with odd double arithmetic registers and unsupported precision or size selections? An odd field in `FnFD` can select FTRV, FSCHG or FRCHG. Only F7FD and FFFD are unmatched in that group.
- **Why it matters** — Mostly decoder correctness and what a debugger shows. Some programs probe for FPU presence through FD; compilers do not emit the odd-register forms on purpose.
- **What the references say** — [R-02](../research/dc/sh4.md) narrows the question. Renesas R01UH0456EJ0702 §5.6.2 pp172–175 and REJ09B0318-0600 §5.6.2 pp107–110 explicitly include every F-prefix word except `0xFFFD` in the FPU-disable definition (*official*, high). FFFD raises illegal or slot illegal. With FD set the prefix rule predicts disable (0x800, or 0x820 in a slot) for the other 305 unmatched words. The disclaimer about undefined words on hardware manual pp172–173 leaves that prediction unverified. With FD clear their execution is unspecified. The double arithmetic encodings specify even registers and the combination SZ = PR = 1 is reserved (software manual tables A.3–A.6 pp411–415 and §6.3.2 p125).
- **How it could be settled** — A hardware test that installs handlers for both exception codes and executes every undefined F-line pattern class with FD in both states, and the odd-register forms with a result dump.
- **Current implementation choice** — [Cpu::execute](../../crates/top-sh7750/src/cpu.rs) raises illegal or slot illegal on failed lookup before testing FD. Shared arithmetic forms accept all register numbers at decode. The decoder applies an even-field mask to FCNVSD, FCNVDS and FSCA.
