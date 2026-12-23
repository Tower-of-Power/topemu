---
system: tdo
component: "Board oscillator and divider inventory"
question: "What system, video and audio oscillator rates and divider chains are fitted across discrete and Anvil retail revisions?"
impact: high
impact_note: an apparently small change to a clock numerator can make an exact scheduler grid too large for shared timing fields
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1005 — Board oscillator and divider inventory

- **Question** — What system, video and audio oscillator rates and divider chains are fitted across discrete and Anvil retail revisions?
- **Why it matters** — An apparently small change to a clock numerator can make an exact scheduler grid too large for shared timing fields.
- **What the references say** — The FZ-1 US guide defines the system and audio roots and a rounded video rate (official). FZ-10E service material lists a 59 MHz oscillator. MAME uses a literal 49.09 MHz NTSC source and 59 MHz PAL source. Later non-Panasonic Anvil evidence varies by board (single-source). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Record PCB, oscillator and ASIC markings and measure oscillator, ARM clock, CLIO video clock and audio clock from the same timebase for each populated profile.
- **Current implementation choice** — The board module is a documentation stub. Carry nominal candidate profiles and separate sensitivity calculations into issue #451. Treat unmeasured variants and phases as provisional.
