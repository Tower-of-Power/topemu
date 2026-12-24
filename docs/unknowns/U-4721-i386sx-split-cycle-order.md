---
system: marty
component: "CPU"
question: "In which order does the 80386SX run the bus cycles of a word or doubleword at an odd address?"
impact: low
impact_note: "visible only when an operand at an odd address covers device registers, or in a bus trace"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4721 — order of split bus cycles

**Question** — In which order does the 80386SX run the bus cycles of a word or doubleword at an odd address?

**Why it matters** — It is visible only when such an operand covers device registers or video memory during display, or in a bus trace.

**What the references say** — The SX data sheet (240187-008, section 5.2) says that such an operand takes two or three locked cycles, not in which order. The console tests measure the total time, not the order.

**How it could be settled** — A bus trace of an 80386SX. The cycle traces of the `SingleStepTests/80386` vectors come from a 386EX and would be indirect evidence.

**Current implementation choice** — Lowest address first.
