---
system: channelf
component: "F8 3851 program storage unit"
question: "What are the 3851's divider phase after a timer load, its choice when both interrupt latches are set, its write-only port reads and its power-on state?"
impact: low
impact_note: "the console wires no 3851 interrupt pin; matters to cartridges and homebrew that use a timer"
filed_from: "[3851 specification](../../crates/top-f8/src/psu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4065 — 3851 timer and interrupt details

**Question** — Four points of the 3851 (and of the 3853, which shares the logic): (1) after a write to the timer port, how many clock periods pass before the first shift; (2) when the timer latch and the external latch are both set, which source is served, given that the control port enables only one at a time; (3) what a read (ROMC 1B) of the interrupt control port or the timer port puts on the data bus; (4) the contents of the timer, the control port, the latches and the port outputs after power-on.

**Why it matters** — A program that times with the timer needs the first interval exact; the others decide rare paths that a test program or a protection could exercise.

**What the references say** — The *F8 User's Guide* gives the shift register (Fig. 3-8), the divide by 31 and a table of load values against counts (Table 3-5). The counts in the table are one less than the shifts needed to reach the time-out state, which suggests the divider is preset at load so that the first shift comes about two periods later (official for the table; the explanation is our inference). §3.6 describes the latches and says the two ports cannot be read back (official, no value given). The *F8 Guide to Programming* (§7.7) says the interrupt logic must be loaded by the program before use (official, no power-on values).

**How it could be settled** — A test program that loads the timer and polls a port in a counted loop until the interrupt arrives, for several load values; a program that sets both latches and reads which vector is taken; reads of the two ports with a known byte left on the bus.

**Current implementation choice** — The divider is set to 29 of 31 at a load. The source enabled by the control port is the one served. The write-only ports do not drive the bus on a read. At power-on the latches are clear, the control port is 0, the port latches are 0 and the timer is in its stopped state.
