---
system: dc
component: "GD-ROM drive"
question: "How long do spin-up, seeks and sector reads take, and which status phases can a program observe between a command and its completion interrupt?"
impact: medium
impact_note: "loading times, streaming audio and video, programs that poll the status"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5261 — GD-ROM drive: timing and status phases

- **Question** — Spin-up time, seek time as a function of distance, the read rate across the disc (constant angular velocity), the delay from command to the first data request, and the delays between the phases of a command.
- **Why it matters** — Streaming titles depend on the read rate; boot code polls the status register.
- **What the references say** — Sega's packet specification gives the phases, the task file after a reset and no durations, except that busy shows within 400 ns of a command. Secondary sources give a nominal maximum speed of twelve times.
- **How it could be settled** — Timing probes on a console; the reference emulator's values as contract meanwhile (owner rule).
- **Current implementation choice** — `top-gdrom` follows the documented phases and holds no clock. `GdRom::wait` and `GdRom::motion` say what takes time, with the distance of a seek and whether the disc must spin up; `top-machine-dc` (`schedule.rs`) supplies placeholders: 1 ms for the reset sequence, 100 µs from a packet to its answer, 10 µs for the other phases, 100 ms for any seek, 1 s to spin up, and the rate of twelve times speed everywhere.
