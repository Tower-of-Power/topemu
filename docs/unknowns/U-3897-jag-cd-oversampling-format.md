---
system: jag
component: "CD drive audio format"
question: "Which drive command does CD_osamp send for 2, 4 and 8 times oversampling?"
impact: resolved
impact_note: "one call of the open CD BIOS"
filed_from: "[Open CD BIOS](../../firmware/jag-open-cd/README.md) (issue #2338)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3897 — Drive format words for CD oversampling

- **Question** — Which drive command does CD_osamp send for 2, 4 and 8 times oversampling?
- **Why it matters** — A title that asks for oversampled audio gets an error from the open CD BIOS.
- **What the references say** — `$7001`, `$7002` and `$7003` for the arguments 0, 1 and 2. The installed code of revision 4.05 sends `$7003` for 3 and above too, so 8 times is not reached (`official (vendor source)`, see the [module](../../crates/top-core/src/jag/cd_bios.rs)).
- **How it could be settled** — Settled for revision 4.05 by the installed code.
- **Current implementation choice** — The open CD BIOS sends the same words.
