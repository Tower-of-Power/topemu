---
system: gamecom
component: "Firmware"
question: "Is there more than one revision of the Game.com internal ROM or system ROM, and does the Pocket Pro carry its own?"
impact: low
impact_note: "firmware matching by digest"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4465 — Firmware revisions

- **Question** — Is there more than one revision of the Game.com internal ROM or system ROM, and does the Pocket Pro carry its own?
- **Why it matters** — A second revision would be refused by a single digest.
- **What the references say** — One public listing gives one digest for each of the two images. It does not say which model they were read from.
- **How it could be settled** — Dumps from a Pocket Pro and from a late first model.
- **Current implementation choice** — `profile::FIRMWARE` lists the two published digests. `Firmware::identify` reports any other image as unknown.
