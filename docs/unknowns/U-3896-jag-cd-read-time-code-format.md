---
system: jag
component: "CD BIOS read call"
question: "Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD?"
impact: low
impact_note: "decoded argument in the debugger"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3896 — Number format of CD BIOS time codes

- **Question** — Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD?
- **Why it matters** — The debugger could print a wrong disc position if it assumed one format.
- **What the references say** — Our specification gives the byte positions of the three fields and no number format. The [CD boot specification](../specs/jag/cd-boot.md) observed a table of contents with `$26` for 38 seconds, so its fields are binary, and binary time codes in the words sent to the drive. That a title may pass a table entry to `CD_read` unchanged is an inference: no source states the format of D0.
- **How it could be settled** — A research pass over the documents the specification already cites, or a call with a position above 9 in one field on a title whose layout is known.
- **Current implementation choice** — The trace prints the three bytes in hexadecimal and converts nothing. The [open CD BIOS](../../firmware/jag-open-cd/README.md) sends them to the drive unchanged, as binary.
