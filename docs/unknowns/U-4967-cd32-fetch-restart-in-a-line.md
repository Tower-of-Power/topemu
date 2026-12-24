---
system: cd32
component: "Alice bit-plane DMA"
question: "What does Alice fetch when bit-plane DMA or the vertical window goes off and on again within one line?"
impact: low
impact_note: "programs that switch bit-plane DMA in the middle of a line"
filed_from: "[Bit-plane DMA](../../crates/top-aga/src/planes.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4967 — A bit-plane fetch started again within a line

- **Question** — When `DMACON` or the vertical display window interrupts a fetch and lets it run again before `DDFSTOP`, in which clock does the fetch start again, with which plane, and when does it end?
- **Why it matters** — It decides how many words each pointer moves in that line, and so whether the lines below are shifted.
- **What the references say** — The Amiga Hardware Reference Manual does not cover it. WinUAE starts a new pattern in the clock in which the conditions hold again and ends the fetch after two units, because the request to stop of the interrupted fetch is still pending. Minimig-AGA lets its sequencer run on while DMA is off and only suppresses the accesses, and starts it at every second clock. Neither says which behaviour was measured. The two also differ on the clocks after the window closes: WinUAE stops after two, Minimig at the end of the unit.
- **How it could be settled** — A project test on a real CD32 that switches `BPLEN` off and on with the Copper at each slot of a line and reads the pointers' effect from the picture.
- **Current implementation choice** — `crates/top-aga/src/planes.rs` starts a new pattern in the clock in which the conditions hold again and runs to the normal stop. After the window closes, two more clocks run.
