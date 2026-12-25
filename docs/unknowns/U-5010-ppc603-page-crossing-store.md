---
system: pippin
component: "PowerPC 603 core"
question: "Can a misaligned store that crosses a page boundary write the first page before a miss or fault on the second page is taken?"
impact: low
impact_note: "restart of faulting unaligned stores"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5010 — Stores that cross a page boundary

- **Question** — Can a misaligned store that crosses a page boundary write the first page before a miss or fault on the second page is taken?
- **Why it matters** — Restart of faulting unaligned stores.
- **What the references say** — The manual says an access that crosses a page can raise the alignment exception (603e user's manual, p. 4-26), and does not say whether part of a store is performed first.
- **How it could be settled** — A hardware test.
- **Current implementation choice** — Both pages are translated before any byte is written.
