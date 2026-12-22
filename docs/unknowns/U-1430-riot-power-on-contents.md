---
system: a2600
component: "RIOT power-on state"
question: "What do the 128 RAM cells and the timer's initial counter contain at power-on on real silicon, per chip and power cycle?"
impact: high
impact_note: "uninitialised RAM reads are a top homebrew bug class; session-seeded meanwhile"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1430 — RIOT power-on RAM and timer counter contents

Reference numbers below refer to the numbered list in `crates/top-riot/src/lib.rs`.

- **Question** — What do the 128 RAM cells and the interval timer's initial counter value (and prescaler phase) contain at power-on on real 6532 silicon, and with what distribution across chips and power cycles?
- **Why it matters** — The 2600 has no BIOS and programs commonly read zero-page RAM before writing it; the initial INTIM value is likewise visible to any program that reads the timer before loading it. Both are classic uninitialised-read bug classes.
- **What the references say** — The datasheet's RES description (p. 6) documents zeroing the four I/O registers, disabling interrupt capability, and (p. 7) arming the negative PA7 edge, with a warning that the PA7 flag may be set by a transition during reset; it does not state RAM or timer-counter contents (official [1]). Stella zeroes the RAM by default (with a randomise option), clears both flags, and seeds the counter from its random generator at ÷1024 with a fresh phase, so its first decrement lands 1024 cycles after the power-on origin (single-source (Stella) [2]). Gopher2600 zeroes chip memory by default and seeds the counter at ÷1024, optionally random (single-source (Gopher2600) [3]). In MAME, device *start* schedules the timer counting at ÷1024, while device *reset* does not touch the timer at all — it leaves it running and resets only the ports and interrupt enables (single-source (MAME) [4]). No hardware measurement was found.
- **How it could be settled** — A test ROM that checksums all 128 cells and reads INTIM before any timer write, run on several consoles/chips with repeated power cycles; record whether values are stable per power cycle and whether they correlate with the environment.
- **Current implementation choice** — Session-seeded, per plan D10: RAM cells and the initial counter value derive from the composition's durable seed; DDRs and output latches power on at zero (the documented RES effect), flags clear, edge polarity negative, prescaler ÷1024 with a fresh phase. See behaviour 12 (`crates/top-riot/src/lib.rs`).
