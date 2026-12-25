---
system: psx
component: "CD-ROM drive"
question: "How long do the motor start and a change of speed take before data arrives?"
impact: medium
impact_note: "start-up and speed changes during streaming"
filed_from: "[CD controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4542 — Spin-up and speed change

- **Question** — How long do the motor start and a change of speed take before data arrives?
- **Why it matters** — A program that changes speed expects the first sector after a delay. No delay at all can overrun its buffers.
- **What the references say** — `psx-spx` ("CDROM Drive", response timings) gives times for command responses and says that spin-up adds to the seek time, without a figure (`doc (psx-spx)`). Mednafen gives a closed lid and a stopped motor one second each, and a change of speed no time (`single-source (Mednafen)`).
- **How it could be settled** — Measure the first sector after a motor start and after a mode change at several disc positions.
- **Current implementation choice** — One second for the motor. A change of speed takes effect after the sector under the head.
