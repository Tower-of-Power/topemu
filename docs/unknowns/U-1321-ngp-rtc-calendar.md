<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1321 · Calendar rollover and phase

**Question.** How do $90 high bits, $97 phase, invalid BCD and decade or month
rollover behave?

**Why it matters.** Medium — clock drift and save restoration.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L437).
[4] FF1335–1375 writes phase and high control bits and FF1440–1486 rereads live
fields. [2] derives phase from packed year bits and indexes month lengths by day. [5]
latches on year read. [3] uses calendar services. None measures carry behaviour.

**How it could be settled.** Set February boundaries in years 09, 10, 12 and 20,
April 30, and year 99. Vary $97 high bits and $90 stop duration independently. Sample
across a carry and repeat with invalid BCD.

**Current implementation choice.** Spec only. Single-source (ares) [2] for live
reads, phase and provisional carry behaviour pending measurement. Preserve exact
subsecond phase per [8].
