---
system: saturn
component: "SMPC commands"
question: "How long does each SMPC command take, when inside the frame may it run, and how are INTBACK peripheral passes timed?"
impact: high
impact_note: "boot sequence, pad reading every frame"
filed_from: "[SMPC](../../crates/top-smpc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4850 — SMPC command durations and INTBACK pass timing

- **Question** — What is the time from the command write to the clearing of the busy flag for each command? Which commands wait for a point in the frame? How long after the first INTBACK result does each peripheral data pass arrive, and what does the SMPC do with a command code the manual does not define?
- **Why it matters** — Software polls the busy flag in loops with timeouts and reads the pads in the vertical blanking interval. A command that ends too early or too late breaks the boot sequence or drops input.
- **What the references say** — The SMPC User's Manual (ST-169-R1, table 2.1, p. 12) gives the longest time of each command, from 30 microseconds for the processor commands to 320 milliseconds for INTBACK, and the rule that peripheral collection starts at a set point of the frame (official, upper limits only; the crate carries the table). The program of the microcontroller is not public.
- **How it could be settled** — A console program that times each command against the free-running timer of the SH-2.
- **Current implementation choice** — The crate takes a duration per command from the board profile (`top_saturn::profile::COMMAND_PERIODS`): 100 ms for the clock changes and SYSRES, the manual's value without the addition that it leaves open, and readings of the reference emulator for the rest. The steps of a peripheral collection take the times of the reference emulator (`top_smpc::intback::time`, a reading), and the collection waits for the end of the vertical blank and, when optimised, until 1.25 ms before the next one would be too late. SETTIME ends with the command echo only (plan ticket SMPC-05). INTBACK with neither status nor peripheral data requested ends without an interrupt. A command written while another runs waits for its end. An undefined code only ends, with the echo if it is below 20h.
