---
system: zeebo
component: "Timing"
question: "How long may an event handler hold the processor before the platform declares the application crashed and resets?"
impact: medium
impact_note: "a game that sits near the limit must not be killed by us, and one that the console would kill should be reported"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5461 — Timing: watchdog limit

- **Question** — How long may an event handler hold the processor before the platform declares the application crashed and resets?
- **Why it matters** — A game that sits near the limit must not be killed by us, and one that the console would kill should be reported.
- **What the references say** — The developer guide states the behaviour without a number.
- **How it could be settled** — A probe applet that busy-waits for increasing times.
- **Current implementation choice** — No watchdog kills a session; a handler that exceeds a configurable limit raises a debugger warning.
