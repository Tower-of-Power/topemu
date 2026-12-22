---
system: gb
component: "TAMA5/TAMA6 MCU"
question: "What is the exact program of the undumped 2 KiB `TAMA6` (`TMP47C243M`) MCU ROM: mode `$2` subcommands, `$0A` ready timing, `TC8521AM` page rules, and buzzer behaviour?"
impact: medium
impact_note: "*Tamagotchi Osutchi to Mesutchi* depends on TAMA6 HLE for saving and RTC progression."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2061 — Bandai TAMA5/TAMA6 undumped 2 KiB MCU ROM, command set and `TC8521AM` timing

- System — `gb`
- Impact — medium
- Source keys and contract — TAMA5 specification (`crates/top-core/src/gb/cart/tama5.rs`), R-CART #762, M-GB epic #742

## Question

What is the exact program executed by the undumped 2048 × 8-bit ROM inside `U3 TAMA6` (Toshiba `TMP47C243M` 4-bit MCU) on the Bandai `TAMA5` board: specifically all mode `$2` subcommands, exact ready-bit (`$0A`) busy timing, `TC8521AM` page-access rules, and cartridge buzzer/alarm behaviour?

## Why it matters

*Game de Hakken!! Tamagotchi Osutchi to Mesutchi* (`$FD`) is completely dependent on TAMA6 HLE for saving, clock progression, and RTC configuration.

## What the references say

SameBoy (`Core/mbc.c:36`) and Gambatte do not implement TAMA5. mGBA (`src/gb/mbc/tama5.c:1-433`) models all four 16-nibble `TC8521AM` pages plus 32 bytes of TAMA6 RAM and mode `$0/$1/$2/$4` commands (with a read bug returning page 0 for pages 1..3 at `tama5.c:340-352`), returning `$F1` immediately on `$0A`. ares (`ares/gb/cartridge/board/tama.cpp:1-348`) notes that the `TMP47C243M` ROM is undumped and models an alternate sequential-index HLE (with calendar bugs at `tama.cpp:280,299`).

## How it could be settled

Decapping and optically reading the 2048 × 8-bit mask ROM of the `TMP47C243M` (`TAMA6`) chip, plus probing `$A000/$A001` ready latency and `TC8521AM` page reads on a physical `BANDAI 020309E4-01-1` PCB.

## Current implementation choice

Implement the 4-page `TC8521AM` BCD calendar RTC + 32-byte TAMA6 internal RAM HLE (fixing the mGBA page-read bug and ares calendar bugs) with deterministic core-clock ticking and immediate `$F1` readiness once `$0A` is selected.

## CART2 implementation findings

Mode `$2` commands `$06/$07` return BCD minutes and hours as listed in the
command table. The `$06` readout-cursor alternative remains unverified.
Bare 32-byte RAM, the canonical 40-byte RTC suffix, and ares's 15-byte
split `.rtc` layout (`ares/gb/cartridge/board/tama.cpp:20-60`,
`single-source (ares)`) are accepted; other trailing lengths are reported
as malformed RTC metadata while preserving internal save RAM. Alarm enable
and page registers are retained while physical alarm signaling remains
undocumented.
