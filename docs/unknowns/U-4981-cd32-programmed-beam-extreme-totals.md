---
system: cd32
component: "Alice programmed beam"
question: "How do the beam counters advance for programmed totals too short for the vertical increment or too large to represent a long period?"
impact: low
impact_note: "Diagnostics or unusual display modes using extreme HTOTAL or VTOTAL"
filed_from: "[Alice beam counters](../../crates/top-aga/src/counter.rs) (issue #3543)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4981 — CD32 beam counters at extreme programmed totals

- **Question** — Does Alice advance the line counter when `HTOTAL` is 0 or 1 and the horizontal counter never reaches 2? How does a long line or field count beyond the highest representable position?
- **What the references say** — The AA chipset specification gives inclusive terminal counts and the additional clock or line of a long period. It does not discuss collisions with the comparator at clock 2 or the end of the readback range. [Pinned WinUAE](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L1979-L1985) derives lengths from the written totals and uses a separate host limit for the vertical total. Its [counter update](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L11437) and [line end compare](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L11660) do not establish CD32 silicon behavior at these settings.
- **Implementation** — Use the inclusive total and preserve forward progress with the existing eight-bit horizontal and eleven-bit vertical counters. Short lines that cannot reach clock 2 advance the line at wrap. A long period is capped at the highest representable position.
- **How it could be settled** — Sample `VPOSR` and `VHPOSR` against a colour-clock trace on a CD32 with `HTOTAL` set to 0, 1 and 255 and `VTOTAL` set to 2047, with and without long periods.
