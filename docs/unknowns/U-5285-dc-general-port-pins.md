---
system: dc
component: "Board"
question: "What is connected to the general port pins of the processor other than the cable and broadcast standard pins?"
impact: medium
impact_note: "a program that reads these pins, perhaps the boot ROM, can take the wrong path"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5285 — General port: pins without a description

- **Question** — How are pins 0 and 1 of the SH-4's general port wired, and what do pins 5 to 7 and 10 to 19 read?
- **Why it matters** — MAME has a special case for pins 0 and 1, which suggests that some program, perhaps the boot ROM, depends on them. Not verified.
- **What the references say** — The system architecture document (§6.1, table 6-1) describes pins 9..8 (cable) and 4..2 (broadcast standard) only. MAME (`src/mame/sega/dccons.cpp`) reads pins 0 and 1 as high when both are inputs, and as one level when one of them is an output.
- **How it could be settled** — A program on a console that sets each pin as input and output in turn; the service manual's circuit diagram.
- **Current implementation choice** — Pins 0 and 1 are one line with a pull-up. The other pins read 0 (`crates/top-dc/src/profile.rs`).
