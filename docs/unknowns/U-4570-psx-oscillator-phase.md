---
system: psx
component: "clock tree"
question: "What are the phase and drift between the CPU and video oscillators on boards that have both, and which video clock does the NTSC PSone board use?"
impact: low
impact_note: "frame pacing against sound over long runs"
filed_from: "[Clock tree specification](../../crates/top-psx/src/clock.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4570 — Oscillator phase and the NTSC PSone video clock

- **Question** — What are the phase and drift between the CPU and video oscillators on boards that have both, and which video clock does the NTSC PSone board use? Boards before the PSone have separate CPU and video oscillators, so the ratio between the two clocks is not exact and varies per console. The European PSone derives the video clock as 11/7 of the system clock. The NTSC PSone is not described.
- **Why it matters** — The ratio decides how many system clocks a frame lasts, which software can measure with a timer. A deterministic machine must fix one value.
- **What the references say** — `psx-spx` (pinouts, video clock): two oscillators, "the GPU clock is not in sync with the CPU clock", and the 11/7 statement for the European PSone only. `doc (psx-spx)`.
- **How it could be settled** — Measure the frame length in system clocks with timer 2 on several consoles of each board type.
- **Current implementation choice** — The video clock is an exact ratio of the system clock: 15625/9856 on NTSC boards, 2804/1785 on PAL boards (ADR-0053), 11/7 on the European PSone. The NTSC PSone uses the NTSC ratio.
