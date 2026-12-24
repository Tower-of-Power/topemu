---
system: marty
component: "Video"
question: "The board has one video crystal of 28.63636 MHz. How are 24.5454, 25.175 and 21.0525 MHz made, and are 25.175 and 21.0525 MHz exact on the console?"
impact: low
impact_note: "sub-line drift of mid-line effects in 24 and 31 kHz modes"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4705 — Where the dot clocks come from

**Question** — The board has one video crystal of 28.63636 MHz. How are 24.5454, 25.175 and 21.0525 MHz made, and are 25.175 and 21.0525 MHz exact on the console?

**Why it matters** — Sub-line drift of mid-line effects in 24 and 31 kHz modes.

**What the references say** — the *FM TOWNS Technical Databook* (3rd ed.) lists the four clocks for the computers. 24.5454 MHz is 270/11 MHz, a 6/7 ratio of the crystal, and matches the line length that the public test discs expect. No source explains the other two. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) uses the same four nominal frequencies, rounded, and does not say where they come from.

**How it could be settled** — A clock measurement on the board, or a long count of controller lines against the 1 µs counter.

**Current implementation choice** — 315/11 MHz, 270/11 MHz, 25 175 000 Hz and 21 052 500 Hz.
