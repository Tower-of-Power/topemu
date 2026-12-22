---
system: snes
component: "Epson RTC-4513 BCD / boot"
question: "Do all RTC-4513 lots match ares/bsnes invalid-BCD counter ripple rules, and what exact registers appear on fresh battery insertion (`LOST = 1`)?"
impact: low
impact_note: "deterministic invalid-BCD ticking without host `gmtime` and factory-cold fixtures"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3041 — Epson RTC-4513 invalid-BCD counter ripple rules and factory battery-insertion state

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

Do all Seiko Epson RTC-4513 production lots follow the exact invalid-BCD nibble transition rules (`$A–$F`) and 32-entry month-length lookup recorded by ares/bsnes, and what exact register values (beyond `LOST = 1`) appear immediately after inserting a fresh coin cell on `SHVC-LDH3C-01`?

## Why it matters

Deterministic RTC emulation cannot delegate to host `gmtime` (which rejects invalid BCD and violates `top-core` determinism), and test fixtures exercising invalid BCD values or fresh-battery boot need an unambiguous baseline.

## What the references say

- ares (`ares/sfc/coprocessor/epsonrtc/time.cpp:30-182`, `epsonrtc.cpp:27-69`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/epsonrtc/`, pin `8e80d2f`) claim bit-exact emulation of invalid BCD values on real RTC-4513 hardware (including `12 -> 13` stepping and parity-dependent wraps on `$9/$A/$B/$D/$E/$F`) and initialize cold state to all zeroes with `LOST = 1` (`single-source (ares/bsnes)` shared lineage; hardware-tested by the original authors without an archived raw test log).
- Mesen2 (`Core/SNES/Coprocessors/SPC7110/Rtc4513.cpp:54-133`, pin `20ba206`) converts BCD fields to host `std::tm` / `gmtime` and does not model invalid BCD counter progression or `LOST`.
- MAME 0.289 (`src/devices/bus/snes/spc7110.cpp:990-1085`, tag `mame0289`) uses standard decimal arithmetic on `second..year` without modeling invalid BCD nibbles.

## How it could be settled

Run an automated register-sweep ROM on a real `SHVC-LDH3C-01` cartridge writing every nibble `$0–$F` into seconds, minutes, hours (12h and 24h), day, month, year, and weekday registers, letting one tick elapse, and logging the resulting nibbles; also capture registers immediately after a cold battery reconnect.

## Current implementation choice

Adopt ares/bsnes's deterministic BCD ripple-counter rules for RTC-4513 ticking (never host `gmtime`) and define explicit `FactoryCold` (all zeroes with `LOST = 1`) and `FixedEpoch` (`2000-01-01 00:00:00` Saturday, `24/12 = 1`, `CAL/HW = 1`, `LOST = 0`) boot policies.


The Stage 1 header gives examples of ripple transitions but does not include
the complete invalid day/month truth table. Stage 2 implements the documented
decimal-unit transitions and uses bounded calendar arithmetic for invalid date
fields. A complete table and independent hardware vectors are needed to
verify invalid dates and counter carry chains.
