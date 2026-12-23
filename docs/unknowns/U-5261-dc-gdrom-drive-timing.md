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

- **Question** — Spin-up time, seek time as a function of distance, the read rate across the disc (constant angular velocity), the delay from command to the first data request, the status register value after each kind of reset, and the status sequence (busy, data request, ready) for each packet.
- **Why it matters** — Streaming titles depend on the read rate; boot code polls the status register.
- **What the references say** — The packet specification gives the phases in outline and no durations. Secondary sources give a nominal maximum speed of twelve times.
- **How it could be settled** — Timing probes on a console; the reference emulator's values as contract meanwhile (owner rule).
- **Current implementation choice** — None. `GdRomState::reset` leaves the status register clear.
