---
system: saturn
component: "SH-2 wiring"
question: "Where do the serial port pins of the two SH-2 processors go in a Saturn?"
impact: low
impact_note: "link cable accessory"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4806 — Wiring of the SH-2 serial ports

- **Question** — Do the serial pins of the master and of the slave reach the communication connector, each other, or nothing?
- **Why it matters** — The link cable uses a serial port. A wrong connection would only be seen by software for that accessory.
- **What the references say** — The manuals consulted name a communication connector but do not give the pin wiring (unknown).
- **How it could be settled** — A schematic of a console board; a continuity check on a console.
- **Current implementation choice** — None. The link cable is out of scope for the first milestones.
