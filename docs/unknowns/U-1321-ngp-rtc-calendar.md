---
system: ngp
component: "Calendar rollover and phase"
question: "How do $90 high bits, $97 phase, invalid BCD and decade or month rollover behave?"
impact: medium
impact_note: clock drift and save restoration
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1321 · Calendar rollover and phase

**Question.** How do $90 high bits, $97 phase, invalid BCD and decade or month
rollover behave?

**Why it matters.** Medium — clock drift and save restoration.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
[4] FF1335–1375 writes phase and high control bits and FF1440–1486 rereads live
fields. [2] derives phase from packed year bits and indexes month lengths by day. [5]
latches on year read. [3] uses calendar services. None measures carry behaviour.

**How it could be settled.** Set February boundaries in years 09, 10, 12 and 20,
April 30, and year 99. Vary $97 high bits and $90 stop duration independently. Sample
across a carry and repeat with invalid BCD.

**Current implementation choice.** BOOTIO1 uses live reads and a free-running
divider (single-source (ares) [2]). Preserve the control byte and explicit
weekday and four-year phase written by firmware. Provisionally use BCD
month lengths, phase zero for leap years, and 99 → 00 with a separate
phase carry. This avoids deriving the phase from packed decimal across
decades. Preserve raw guest writes, including invalid BCD. Their carry
behaviour remains unqualified. The saved next second and machine cut
retain both divider remainders per [8].

**RTC1 update (2026-12-17).** The year carry now keeps `$97` bits 7–6 like the
weekday step does, and the leap counter reads only bits 5–4, so a guest-set
upper pair never changes month lengths. Whether silicon keeps or clears those
bits stays unmeasured. Elapsed off time takes the same carries as live time
(`Rtc::elapse` against `Rtc::second` in `top-ngp`, tested equal for valid and
raw seconds), and a raw seconds byte is stepped one second at a time.
