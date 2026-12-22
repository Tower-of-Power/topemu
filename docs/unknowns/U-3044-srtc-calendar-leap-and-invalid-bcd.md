---
system: snes
component: "Sharp S-RTC calendar"
question: "How does Sharp S-RTC silicon handle year `2100` leap rules, midnight weekday rollover (omitted in ares/bsnes), invalid BCD/month nibbles, and battery-loss cold state?"
impact: low
impact_note: "long-range offline catch-up and multi-day determinism on `SHVC-LJ3R-01`"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3044 — Sharp S-RTC century leap years, weekday rollover, invalid nibbles, and cold-boot state

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

On physical Sharp S-RTC silicon (`SHVC-LJ3R-01`), does February 2100 have 28 or 29 days (full Gregorian century rule vs simple 4-year rule), how does the chip handle midnight day-of-week rollover and invalid nibble values (`$A–$F` in BCD fields, `$0`/`$D–$F` in month), and what register contents appear after battery removal and reinsertion?

## Why it matters

Long-range offline elapsed-time advancement, multi-day gameplay across midnight, and fresh-battery startup in *Daikaijuu Monogatari II* depend on deterministic calendar rollover rules and weekday consistency.

## What the references say

- Mesen2 (`20ba206`) does not implement S-RTC.
- ares (`ares/sfc/coprocessor/sharprtc/time.cpp:1-83`, `sharprtc.cpp:17-25`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/sharprtc/time.cpp:1-83`, pin `8e80d2f`) implement the full Gregorian leap-year rule (`% 400`, `% 100`, `% 4`) and compute weekday from `1000-01-01 = Wednesday` on nibble-11 writes, initialize cold state to all zeroes, and contain a defect in their day-rollover handler that omits incrementing `weekday` on midnight rollover.
- MAME 0.289 (`src/devices/bus/snes/rom21.cpp:95-172`, tag `mame0289`) uses host local time for ticking and clamps weekday calculation to epoch `1900-01-01 = Monday`.
- None of the references document measured hardware behaviour for invalid BCD nibbles (`$A–$F`) or month `$0`/`$D–$F` on Sharp S-RTC silicon.

## How it could be settled

Program a physical `SHVC-LJ3R-01` S-RTC via `$2801` to `2099-12-31 23:59:59`, `2100-02-28 23:59:59`, and invalid nibbles (e.g. second = `$FA`, month = `$00`/`$0D`), wait 2 seconds, and read back all 13 nibbles via `$2800`; also read `$2800` immediately after reconnecting a fresh battery.

## Current implementation choice

Follow the Gregorian leap-year rule and `1000-01-01 = Wednesday` weekday formula from ares/bsnes, fix the ares/bsnes day-rollover omission by advancing `weekday = (weekday + 1) % 7` on every day rollover, clamp invalid month lookups safely (`(month.wrapping_sub(1)) % 12`) without panicking, and expose explicit `FactoryCold` (all zeroes) and `FixedEpoch` (`2000-01-01 00:00:00` Saturday) boot policies.
