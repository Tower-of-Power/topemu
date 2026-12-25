---
system: intv
component: "STIC background"
question: "In Foreground/Background mode, which bits of a background word form which bits of the background colour?"
impact: resolved
impact_note: "background colours of every title that uses the mode"
filed_from: "[STIC](../../crates/top-stic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4311 — STIC: background colour bit order in Foreground/Background mode

- **Question** — In Foreground/Background mode, which bits of a background word form which bits of the background colour?
- **Why it matters** — A wrong order swaps background colours in every title that uses the mode.
- **What the references say** — The write-ups agree that word bits 9, 10, 12 and 13 hold the background colour. The reference emulator forms colour bit 3 from word bit 12, bit 2 from word bit 13 and bits 1:0 from word bits 10:9, which is the order the author had from the documentation (consensus of two readings). A comment in the reference emulator is certain of bits 3, 1 and 0 only.
- **How it could be settled** — Display a card with word bit 13 alone set on a console.
- **Current implementation choice** — The order above, in `background.rs` of `top-stic`.
