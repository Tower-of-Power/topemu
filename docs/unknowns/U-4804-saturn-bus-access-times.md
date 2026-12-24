---
system: saturn
component: "CPU bus"
question: "How many clocks does each device on the Saturn CPU bus take per access, and per cache line fill?"
impact: high
impact_note: "speed of both main processors"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4804 — Access time of each device on the Saturn CPU bus

- **Question** — For the boot ROM, both work RAMs, the backup RAM, the SMPC, the A-bus areas and each B-bus chip: how many system clocks do an 8, 16 and 32-bit read and write and a 16-byte cache line fill take, and what does a refresh add?
- **Why it matters** — The access times set the speed of both main processors and so the length of every software loop.
- **What the references say** — The Saturn manuals name bus widths and allow the wait values of the A-bus to be programmed in the SCU. A table for all devices has not been found in them (unknown).
- **How it could be settled** — The reference emulator values first (plan ticket R-04); then a console program that times blocks of accesses to each area with the free-running timer.
- **Current implementation choice** — The table in `top_saturn::bus`, readings of the reference emulator. Each long word of a cache line fill counts as an access of its own.
