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

**What the references say** — The project has not found a statement for the SX in the documents read so far. The console tests measure the total time, not the order.

**How it could be settled** — The bus cycle chapter of the 386 SX data sheet, or the cycle traces of the `SingleStepTests/80386` vectors, if they record this case.

**Current implementation choice** — Lowest address first.
