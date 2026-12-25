---
system: jag
component: "CD BIOS read call"
question: "Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD?"
impact: resolved
impact_note: "decoded argument in the debugger"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3896 — Number format of CD BIOS time codes

- **Question** — Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD?
- **Why it matters** — The debugger could print a wrong disc position if it assumed one format.
- **What the references say** — Binary. Atari's read sample passes `$010737` for 01:07:55, and `CD_read` sends the three bytes to the drive unchanged (`official (vendor source)`, see the [module](../../crates/top-core/src/jag/cd_bios.rs)). The [CD boot specification](../specs/jag/cd-boot.md) observed a table of contents with `$26` for 38 seconds, so its fields are binary too.
- **How it could be settled** — Settled by the sample and the installed code.
- **Current implementation choice** — The trace shows the time in decimal. The open CD BIOS sends the bytes unchanged.
