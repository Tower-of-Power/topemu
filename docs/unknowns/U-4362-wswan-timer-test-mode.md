---
system: wswan
component: "Timers"
question: "What do the timer test bits of port 0xA3 do?"
impact: low
impact_note: "test-only register"
filed_from: "[top-wswan](../../crates/top-wswan/src/timer.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4362 — Timer test mode

**Question** — What do the timer test bits of port 0xA3 do?

**Why it matters** — A diagnostic that sets the test bits could see interrupts at a different rate.

**What the references say** — [WSdev, SoC](https://ws.nesdev.org/wiki/SoC)
describes two 8-bit counters in place of each 16-bit counter and a zero
result with equal reload bytes. The exact behaviour and bit 2 remain open
(`single-source (WSdev)`).

**What the reference emulator does** — The test bits are stored and have no
effect (`single-source (Mesen2)`, `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.cpp:350-353`).

**Settled for normal mode** — [WSHWTest v0.2.3, README.md:28-39](https://github.com/FluBBaOfWard/WSHWTest/blob/41f94fdab20d706b4ed17d3677e84862d45a6b6e/README.md#L28-L39)
corrects the earlier description of a single request. A disabled timer
held at one compares equal on every tick. Only the write-back is disabled.
This agrees with [WSdev, Timers](https://ws.nesdev.org/wiki/Timers) and
`ref: Mesen2@b9fa69dd:Core/WS/WsTimer.cpp:11-35,65-73` (`consensus`).
The program's pending-bit check alone cannot count repeated requests.
The TEST1 cartridge acknowledges between successive ticks of each timer.

**How it could be settled** — Compare the counter readback and acknowledged
interrupt count for equal and unequal reload bytes on each chip, switching
one test bit at a time.

**Current implementation choice** — `Timer::tick` requests an interrupt on
every normal tick at one. `Timer::tick_test_mode` returns `None` and the
test bits have no effect on the board.
