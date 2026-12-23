---
system: a8
component: cartridge
question: "How do M3002 date/time writes and status behave during an update, including reads or writes that straddle a second boundary?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3356 — R-Time 8 clock writes and update status

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

How do M3002 date/time writes and status behave during an update, including reads or writes that straddle a second boundary?

## Why it matters

Drivers set and poll the RTC through the same nibble port.

## What the references say

[Altirra Hardware Reference Manual](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf), p. 208, describes writable BCD clock fields and the nibble sequence. [Altirra 4.40](https://virtualdub.org/altirra.html), rtime8.cpp:63–140, always returns idle status at phase zero and ignores writes to locations 0–6. MAME at 83e7f7b5, rtime8.cpp:25–60, delegates its port to a clock device.

## How it could be settled

Capture status around a second boundary on an original device and test writes at each location.

## Current implementation choice

Start with Altirra's protocol choices and run calendar time from a deterministic external seed plus emulated ticks.
