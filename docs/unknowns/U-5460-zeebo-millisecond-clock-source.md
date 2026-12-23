---
system: zeebo
component: "Timing"
question: "What drives the millisecond clocks an applet reads: tick period, granularity, and the documented difference in cost between the uptime call and the time-of-day call?"
impact: medium
impact_note: "pacing code in games reads it every frame"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5460 — Timing: millisecond clock source

- **Question** — What drives the millisecond clocks an applet reads: tick period, granularity, and the documented difference in cost between the uptime call and the time-of-day call?
- **Why it matters** — Pacing code in games reads it every frame.
- **What the references say** — The developer guide says timers have millisecond resolution and that the time-of-day call takes a few milliseconds longer than the uptime call.
- **How it could be settled** — A probe applet that samples both clocks in a tight loop.
- **Current implementation choice** — Uptime is the emulated time since session start in whole milliseconds; the time-of-day call costs a fixed extra amount in the pacing model.
