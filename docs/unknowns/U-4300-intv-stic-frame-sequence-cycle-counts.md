---
system: intv
component: "STIC frame sequence"
question: "What are the exact machine-cycle counts of the STIC frame sequence: the two access windows after the interrupt, the bus request before each card row, and the extra row under vertical delay?"
impact: high
impact_note: "raster effects, skipped rows, every timing-sensitive title"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4300 — STIC frame sequence: stic frame sequence cycle counts

- **Question** — What are the exact machine-cycle counts of the STIC frame sequence: the two access windows after the interrupt, the bus request before each card row, and the extra row under vertical delay?
- **Why it matters** — Raster effects, skipped rows, every timing-sensitive title.
- **What the references say** — The Intellivision Wiki gives an interrupt period of 14 934 cycles, the interrupt line held for 3 791, a register window of about 2 900 cycles, a graphics-memory window of about 3 796 and a bus request of 114 cycles per row that the CPU must honour within about 57 (single-source each). The prose STIC documentation of the SDK-1600 describes the same structure. None gives a cycle-exact schedule with the position of each request inside its scan line.
- **How it could be settled** — Run a probe program on a console that counts cycles between the interrupt and the first refused register write, and that measures stolen time per row with and without vertical delay; compare against the reference emulator's documented schedule.
- **Current implementation choice** — Use the reference emulator's schedule as the contract (D2 of the plan). The constants live in one table in the video chip crate and carry this number.
