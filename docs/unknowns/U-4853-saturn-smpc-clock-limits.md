---
system: saturn
component: "SMPC real-time clock"
question: "What does the Saturn's clock do with a date that does not exist, and after the year 2099?"
impact: low
impact_note: "software that sets a wrong date"
filed_from: "[SMPC](../../crates/top-smpc/src/rtc.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4853 — Limits of the SMPC clock

- **Question** — What do the registers hold after SETTIME with a day, month, weekday or time that does not exist, and how do they count on? Is 2100 a leap year for the clock? Does SETTIME start a new second?
- **Why it matters** — Only software that sets such a date can see it.
- **What the references say** — The SMPC User's Manual (ST-169-R1, p. 46) calls the value undefined and says that leap years are right until 2099 (official). Mednafen (reading of its source) keeps the bytes and counts each digit up from there, takes every fourth year as a leap year by the last two digits, and starts a new second with SETTIME.
- **How it could be settled** — A console program that sets such dates and reads them back over a few seconds.
- **Current implementation choice** — A date that does not exist becomes the date of a cold reset. Every fourth year is a leap year, also 2100. SETTIME starts a new second.
