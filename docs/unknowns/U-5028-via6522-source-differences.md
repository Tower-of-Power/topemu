---
system: pippin
component: "6522 VIA"
question: "Where the 6522 data sheets and the reference emulator differ, and what does the chip do in the single clocks around an access?"
impact: low
impact_note: "timer 1 read back after a one-shot, pulse counting, and the shift register while it is disabled"
filed_from: "[6522 VIA](../../crates/top-via6522/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5028 — 6522: differences between the sources

- **Question** — (a) Does timer 1 load its latch after a one-shot time-out, or go on counting down? (b) Does timer 2 raise its flag with the `N`th pulse on `PB6` or with the one after it? (c) Does `CB1` shift bits in while the shift register is disabled? (d) What does `CB2` show after a transfer ends? (e) After how many clocks does the first shift edge follow an access, and when does the first edge come in the modes that timer 2 clocks? (f) Does free-run mode, selected after a one-shot has ended, raise the flag without a new load?
- **Why it matters** — Operating systems read a timer back to measure time, and a serial driver changes the shift mode while the other side is active.
- **What the references say** — MOS MCS6522 preliminary data sheet (1977) and WDC W65C22 data sheet: (a) goes on counting down; (b) the flag rises when the counter reaches zero, and MOS figure 7 shows it with the `N`th pulse; (c) disabled; (d) MOS: `PCR` decides, WDC: the last bit stays; (e) shown in drawings without numbers; (f) the flag rises at each time-out (official). MAME `43299ee9`, `6522via.cpp`: (a) loads; (b) one pulse later; (c) shifts; (d) the last bit stays; (e) two clocks at the clock rate, `N + 2` clocks for timer 2; (f) no (one emulator).
- **How it could be settled** — Published measurements of a 6522, or a test program on hardware that has one. A chip that contains only the logic of a 6522 can differ and needs its own measurement.
- **Current implementation choice** — `crates/top-via6522`: (a), (c) and (d) as MAME; (b) and (f) as the data sheets; (e) two clocks at the clock rate, and each pass of the low byte of timer 2 through zero gives an edge.
