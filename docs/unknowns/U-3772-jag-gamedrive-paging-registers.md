---
system: jag
component: "GameDrive page map"
question: "Which registers or link commands does the real GDBIOS use to set pages and write enable, what is the page map after reset, and does write enable cover all pages?"
impact: high
impact_note: "running an unmodified GDBIOS block"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3772 — GameDrive page and write-enable control

- **Question** — Which registers or link commands does the real GDBIOS use to set pages and write enable, what is the page map after reset, and does write enable cover all pages?
- **Why it matters** — With a GDBIOS block from real firmware, paging fails until this is known. A block written for TopEmu does not need it.
- **What the references say** — The published bindings only call functions 4, 5 and 6 of the block (`official`). Virtual Jaguar assumes page N on bank N after reset and a global write enable, and uses a private register for its own block (`single-source`).
- **How it could be settled** — A program on a real board that saves the 4 KiB block to the card and reads marked banks before any page call. Study of that block needs its own research task and a decision on its use.
- **Current implementation choice** — In `gamedrive`: page N starts on bank N and one enable covers all pages. The control registers are not modelled; the code that serves the GDBIOS functions sets both.
