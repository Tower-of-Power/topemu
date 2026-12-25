---
system: psx
component: "timers"
question: "Does the counter also keep its value for a second tick when it does not count the system clock, does a mode write clear the reached bits, how long is the interrupt pulse, and does sync mode 3 change the mode register?"
impact: medium
impact_note: "software that polls timers closely"
filed_from: "[Timer specification](../../crates/top-psx/src/timers.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4586 — Timer edge cases

- **Question** — Does the counter also keep its value for a second tick when it does not count the system clock, does a mode write clear the reached bits, how long is the interrupt pulse, and does sync mode 3 change the mode register?
- **Why it matters** — Timing loops and some audio drivers read the counters and the reached bits directly.
- **What the references say** — `psx-spx` ("Timers") states that the counter keeps its value for two clock cycles after a write and after a return from the target, with an example that counts the system clock. It gives the pulse as "a few clock cycles" and is silent on the other two points (`doc (psx-spx)`).
- **How it could be settled** — Test programs that read the counter on consecutive clocks around the target and inspect the mode register after each case.
- **Current implementation choice** — The second tick exists for the system clock only. A mode write keeps bits 11 and 12. A pulse is reported as one interrupt edge with bit 10 left set. Sync mode 3 releases the counter without changing the mode register.
