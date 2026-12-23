---
system: jag
component: "Skunkboard board firmware"
question: "What did firmware 4.0.0 change that a program or an emulated upload can see?"
impact: low
impact_note: "support for the newest board firmware"
filed_from: "[Skunkboard](../../crates/top-cart/src/skunkboard.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3769 — Skunkboard firmware 4.0.0

- **Question** — What did firmware 4.0.0 change that a program or an emulated upload can see?
- **Why it matters** — The upload protocol and the start rules in the specification come from the sources of older versions.
- **What the references say** — Version 4.0.0 is published as a binary only (SHA-1 `e61c16479c09565b0134d072457fc53ddd8f41ca`). The newer hardware revisions have EEPROM selection, which the change may serve.
- **How it could be settled** — Published release notes or source from the author, or a run of the user-supplied image against the board model.
- **Current implementation choice** — None yet. Plan: accept the image, and test uploads with 2.0.5, 3.0.1 and 3.0.2 first.
