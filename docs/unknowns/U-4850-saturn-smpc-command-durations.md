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
- **How it could be settled** — The reference emulator's values first (plan ticket R-09); then a console program that times each command against the free-running timer of the SH-2.
- **Current implementation choice** — The crate takes a duration per command from the board profile, and each INTBACK step uses the INTBACK value. SETTIME ends with the command echo only (plan ticket SMPC-05). INTBACK with neither status nor peripheral data requested ends without an interrupt. A command written while another runs replaces it, without the effect of the first. An undefined code ends after one period with the echo and no effect.
