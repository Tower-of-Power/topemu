---
system: pippin
component: "PowerPC 603 core"
question: "What does the 603 return for a single-precision multiplication whose operands do not fit binary32?"
impact: low
impact_note: "software that feeds double-precision values to single-precision instructions"
filed_from: "[PowerPC 603 floating-point unit](../../crates/top-ppc/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5014 — Wide operands of single-precision multiplications on the 603

- **Question** — What does the 603 return for a single-precision multiplication whose operands do not fit binary32?
- **Why it matters** — Software that feeds double-precision values to single-precision instructions.
- **What the references say** — The architecture calls the result undefined (Programming Environments Manual, p. 3-19). DingusPPC multiplies the whole operands and rounds the product. A test program validated on a 750CL-compatible processor shows frC rounded to 24 bits before the multiplication, without a status bit, and the DingusPPC vectors have the same result for one operand.
- **How it could be settled** — The multiplication section of that test program on a 603.
- **Current implementation choice** — The whole operands are used and the product is rounded once. The behaviour of the later part is not copied to the 603.
