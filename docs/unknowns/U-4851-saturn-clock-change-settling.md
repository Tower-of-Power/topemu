---
system: saturn
component: "SMPC clock change"
question: "How much time beyond 100 ms does CKCHG need, and where do reset release, clock lock, NMI and SF clearing fall?"
impact: medium
impact_note: "programs that switch the horizontal resolution"
filed_from: "[SMPC](../../crates/top-smpc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4851 — Settling time and order of a Saturn clock change

- **Question** — During CKCHG352 or CKCHG320, which edge switches the clock, how long is each device held in reset and when does the master receive NMI relative to clock lock and SF clearing?
- **Why it matters** — The master resumes and reinitialises the chips after the display gap. An early return can expose a device still in reset.
- **What the references say** — [R-03, clock change](../research/saturn/timing.md#clock-change) distinguishes the official 100 ms minimum and final device states (S1) from the model sequences. Mednafen applies the queued rate at frame start and waits for video events before NMI (single-source, M1, M3–M5). Ymir uses a shortened delay and requests NMI before changing rates (single-source, Y5). Neither measures reset or PLL settling.
- **How it could be settled** — On identified NTSC and PAL boards, invoke the boot ROM routine in both directions at several legal raster phases. Trigger on the command write. Capture DOTSEL, system clock, sync, reset pins and master NMI against an independent time base. Bound SF clearing with timestamped reads and separate routine return from hardware completion.
- **Current implementation choice** — The board budgets 400,000 SMPC clocks (100 ms). One completion effect stops the slave, resets the devices and requests the new clock. The machine handles clock handover and master NMI then (T3). The extra delay remains unknown.
