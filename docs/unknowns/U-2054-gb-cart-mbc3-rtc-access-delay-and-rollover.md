---
system: gb
component: "MBC3 RTC timing"
question: "What happens when software accesses MBC3 RTC registers faster than the 4 µs inter-access window, and do all revisions match `rtc3test` on `60..63`/`24..31` wraparound?"
impact: medium
impact_note: "Tight RTC polling loops (especially CGB double-speed) and `rtc3test` edge cases."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2054 — MBC3 RTC 4 µs inter-access timing window and silicon-revision rollovers

- System — `gb`
- Impact — medium
- Source keys and contract — MBC3/MBC30 specification (`crates/top-core/src/gb/cart/mbc3.rs`), R-CART #762, M-GB epic #742

## Question

What happens on physical MBC3/MBC3A/MBC3B/MBC30 silicon when software reads or writes RTC registers faster than the recommended 4 µs (4 normal-speed M-cycles) inter-access delay, and do all MBC3 silicon revisions match `rtc3test` on out-of-range `60..63` / `24..31` counter wraparound?

## Why it matters

Tight RTC polling loops (especially in CGB double-speed mode where 4 µs is 8 M-cycles) could drop writes or read stale data if hardware enforces a synchronizer busy window across the 32.768 kHz clock domain.

## What the references say

Pan Docs (`src/MBC3.md:92-95`) recommends waiting 4 µs between separate RTC register accesses without specifying the failure mode if violated. `rtc3test` (`rtc3test/tests.md:50-99`, hw-claimed) documents exact 6/6/5/9-bit binary rollover (`63 -> 0` without carry, `31 -> 0` without carry) and sub-second write preservation/reset. None of SameBoy, Gambatte, mGBA, or ares emulate a 4 µs RTC access busy/drop penalty.

## How it could be settled

A hardware test ROM performing back-to-back RTC writes and reads at 1, 2, 3, 4 and 8 M-cycle spacing (normal and CGB double speed) across MBC3, MBC3A, MBC3B and MBC30 cartridges.

## Current implementation choice

Apply RTC reads and writes immediately without a 4 µs stall/drop penalty, and implement the exact 6/6/5/9-bit rollover and sub-second divider semantics verified by `rtc3test`.
