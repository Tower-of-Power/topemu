---
system: wswan
component: "Timers"
question: "What do the timer test bits of port 0xA3 do, and does a stopped timer standing at one raise its interrupt once or on every tick?"
impact: low
impact_note: "test-only register; the stopped-timer case affects a rare interrupt pattern"
filed_from: "[top-wswan](../../crates/top-wswan/src/timer.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4362 — Timer test mode and the stopped timer at one

**Question** — What do the timer test bits of port 0xA3 do, and does a stopped timer standing at one raise its interrupt once or on every tick?

**Why it matters** — A program that sets the test bits, or leaves a disabled timer at one with its interrupt enabled, would see interrupts at a different rate.

**What the references say** — The WSdev wiki ("SoC", https://ws.nesdev.org/wiki/SoC, single-source) says the test bits split each 16-bit counter into two 8-bit down counters, that the counter stays at zero when both reload bytes are equal, and that the exact behaviour is unknown; bit 2 of the port is unknown too. The Timers page (https://ws.nesdev.org/wiki/Timers) says a reload of one raises the interrupt even with the countdown disabled. The WSHWTest README (v0.2.2, test-measured) says the enable bit gates the write-back of the decremented value and that a counter at one with the timer off "still fires once".

**What the reference emulator does** — `single-source (Mesen2)`. The test bits are stored and have no effect `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.cpp:350-353`. A counter at one raises its interrupt on every tick, enabled or not; a disabled one stays at one and so raises it again on the next tick `ref: Mesen2@b9fa69dd:Core/WS/WsTimer.cpp:11-35`. Writing a reload byte also loads the counter `ref: Mesen2@b9fa69dd:Core/WS/WsTimer.cpp:65-73`. This differs from the "still fires once" of the `WSHWTest` README.

**How it could be settled** — Run WSHWTest and a small program that counts timer interrupts per frame with the timer disabled at one, with and without the test bits, on the three chips.

**Current implementation choice** — `Timer::tick` raises one interrupt for a stopped counter at one and then waits for a counter write or an enabled tick. `Timer::tick_test_mode` returns `None`: the test mode is not modelled.
