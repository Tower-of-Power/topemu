---
system: coleco
component: "50 Hz console clock"
question: "Does the 50 Hz console clock its Z80A from the same 7.15909 MHz crystal as the 60 Hz console?"
impact: medium
impact_note: "CPU clocks per field on the 50 Hz console"
filed_from: "[top-coleco](../../crates/top-coleco/src/timing.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4000 — Clock source of the Z80A on the 50 Hz console

- **Question** — Does the 50 Hz console clock its Z80A from the same 7.15909 MHz crystal as the 60 Hz console?
- **Why it matters** — The number of processor clocks per line and per field on the 50 Hz console follows from it.
- **What the references say** — A community redraw of the logic board shows the same 7.15909 MHz crystal plus a 4.433618 MHz crystal used only by the colour encoder. Coleco's manual describes the 60 Hz board only.
- **How it could be settled** — Coleco's or CBS's service documentation for the 50 Hz board, or a frequency measurement on the Z80 clock pin.
- **Current implementation choice** — Both field rates use the same tick grid: 228 processor clocks per line, 313 lines at 50 Hz.
