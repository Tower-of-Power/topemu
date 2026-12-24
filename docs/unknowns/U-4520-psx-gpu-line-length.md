---
system: psx
component: "video timing"
question: "How many video clocks does one line last, and where does the half clock go?"
impact: low
impact_note: "sub-line video timing; frame length differs by 0.02 percent"
filed_from: "[Clock specification](../../crates/top-psx/src/clock.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4520 — Video clocks per line

- **Question** — How many video clocks does one line last, and where does the half clock go?
- **Why it matters** — The line length sets the frame rate and the point where horizontal blanking interrupts and timer 1 ticks arrive.
- **What the references say** — `psx-spx` ("GPU Timings") gives 3413 and 3406 clocks with question marks in its older notes. The refresh rates in the same section (59.940 and 59.826 Hz, 50.000 and 49.761 Hz) agree with 3412.5 and 3405 (`doc (psx-spx)`; the division is `inferred`).
- **How it could be settled** — Count system clocks over many frames with a timer, in both video modes, on a board whose oscillators are measured.
- **Current implementation choice** — The clock module holds 3412.5 and 3405 clocks, in half clocks. How a line spends the half clock belongs to the graphics crate.
