---
system: tdo
component: "Cold and retained state"
question: "Which values are defined at hardware reset release and which first appear after firmware initialization?"
impact: high
impact_note: "determines deterministic initial state, battery-save handling and meaningful reset traces"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1008 — Cold and retained state

- **Question** — Which values are defined at hardware reset release and which first appear after firmware initialization?
- **Why it matters** — Determines deterministic initial state, battery-save handling and meaningful reset traces.
- **What the references say** — The vendor documents cause bits, overlay and later firmware initialization (official). Opera zeroes fresh volatile storage and fresh NVRAM. MAME defaults NVRAM to FF. They disagree on initial VINT and slack registers (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Trace earliest reads on repeated cold starts and warm resets, using known patterns before warm reset. Observe CLIO cause, enable, comparison and slack registers and MADAM status before ROM writes.
- **Current implementation choice** — The board module is a documentation stub. Use deterministic reference defaults when a software-visible initial value lacks a hardware contract. Preserve existing battery SRAM.
