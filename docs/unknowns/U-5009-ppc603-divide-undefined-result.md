---
system: pippin
component: "PowerPC 603 core"
question: "What value does the 603 leave in rD after a divide by zero or 0x80000000 / -1?"
impact: low
impact_note: "software that reads the undefined quotient"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5009 — Undefined quotient of the divide instructions

- **Question** — What value does the 603 leave in rD after a divide by zero or 0x80000000 / -1?
- **Why it matters** — Software that reads the undefined quotient.
- **What the references say** — The architecture says the quotient is undefined. DingusPPC writes zero for every model but the 601, with a note that this was tested on a later part (G4). Its instruction vectors instead have all ones after divw with a negative dividend; their origin is not stated.
- **How it could be settled** — A hardware test, or the reference emulator with its source for the value.
- **Current implementation choice** — The executor writes zero and sets overflow when OE is set.
