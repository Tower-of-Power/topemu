---
system: intv
component: "STIC background"
question: "In Foreground/Background mode, which bits of a background word form which bits of the background colour?"
impact: medium
impact_note: "background colours of every title that uses the mode"
filed_from: "[STIC](../../crates/top-stic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4311 — STIC: background colour bit order in Foreground/Background mode

- **Question** — In Foreground/Background mode, which bits of a background word form which bits of the background colour?
- **Why it matters** — A wrong order swaps background colours in every title that uses the mode.
- **What the references say** — The write-ups agree that word bits 9, 10, 12 and 13 hold the background colour (consensus). The bit diagrams on the Intellivision Wiki are images and could not be read in the research session; the prose STIC documentation was unreachable. The order used here comes from the author's earlier reading of that documentation (single-source, unverified).
- **How it could be settled** — Read the bit diagram of the STIC documentation (plan ticket B1), or display a card with each single bit set on a console.
- **Current implementation choice** — Colour bit 3 from word bit 12, bit 2 from word bit 13, bits 1:0 from word bits 10:9.
