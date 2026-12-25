---
system: wswan
component: "S-3511A clock"
question: "Which divider bits drive the frequency interrupt of the S-3511A, what restarts its divider, and what does its output do when the interrupt mode changes?"
impact: low
impact_note: "only programs that use the cartridge clock interrupt, or measure less than a second"
filed_from: "[top-wswan](../../crates/top-wswan/src/rtc.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4381 — Divider and interrupt output of the cartridge clock

**Question** — Which divider bits drive the frequency interrupt of the S-3511A, what restarts its divider, and what does its output do when the interrupt mode changes?

**Why it matters** — The answers move the first interrupts after a program sets the clock by up to a second.

**What the references say** — The WSdev wiki ("Real-Time Clock", https://ws.nesdev.org/wiki/Real-Time_Clock, single-source) lists sixteen frequencies, 32768 Hz to 1 Hz, one per bit of the alarm word, but its text uses the lower 15 bits of the word and a 15-bit divider. It says that it is unknown whether a reset clears the divider, and does not say it for a write of the date or the time. It does not describe a latched output when one interrupt mode replaces another. The Seiko S-3511A datasheet (pp. 8–12) confirms all sixteen frequency taps (`0`–`15`, 32768 Hz to 1 Hz) ANDed together, and is tracked for divider/mode-transition edge details in [U-3541](U-3541-s3511a-serial-and-divider-transitions.md).

**What the reference emulator does** — Mesen2 b9fa69dd has no clock for this system.

**How it could be settled** — Measure the interrupt period for each bit of the alarm word on a WonderSwan Bandai 2003 cartridge, and the time from a reset, a date write and a time write to the next second.

**Current implementation choice** — WonderSwan now uses `top-s3511a` (all sixteen bits from the datasheet, divider kept continuous, latch cleared on mode change unless entering minute-edge within 10 ms of minute carry). See [U-3541](U-3541-s3511a-serial-and-divider-transitions.md) for the remaining chip-level timing questions and [U-4384](U-4384-wswan-rtc-datasheet-divergences.md) for WSdev divergences.
