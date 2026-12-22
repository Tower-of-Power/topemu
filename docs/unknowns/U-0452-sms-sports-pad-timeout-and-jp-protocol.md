---
system: sms
component: "Sports Pad"
question: "How long can TH remain idle on the US Sports Pad before its phase resets?"
impact: medium
impact_note: motion sampling
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0452 — US and Japanese Sports Pad timing

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

How long can TH remain idle on the US Sports Pad before its phase resets? How does the Japanese Toshiba-based SP-500 time its free-running phases?

## Why it matters

A game pauses between nibbles and between reports. A premature timeout swaps the X/Y nibbles.

## What the references say

Sega’s [trackball programming sequence](https://www.smspower.org/Development/SMSOfficialDocs) (p. 26, official) starts with STROBE high. Lower it and wait 80 µs before reading the first nibble. Drive high, low and high for the next three reads, waiting 40 µs each time. The manual leaves the retail device and the maximum idle interval unspecified.

MAME chooses 512 Z80 clocks (about 143 µs NTSC) for the US timeout and five phases at 50 µs intervals for the Japanese unit. The shorter waits observed in software describe polling cadence. ares uses 60 µs of low TH. GPGX steps on TH edges with no timeout. `ref: mame@14a711c:src/devices/bus/sms_ctrl/sports.cpp:145-195`, `ref: mame@14a711c:src/devices/bus/sms_ctrl/sportsjp.cpp:10-41,108-112`, `ref: ares@99a40a4:ares/ms/controller/sports-pad/sports-pad.cpp:16-52,68-97`, `ref: Genesis-Plus-GX@2499cd3:core/input_hw/sportspad.c:55-114` (single-source each).

## How it could be settled

Vary inter-strobe delays from 10 to 500 µs on both peripherals and capture TH, buttons and data. Distinguish phase reset from clearing accumulated motion.

## Current implementation choice

Use a provisional 512 Z80 clocks for the US timeout and present X high, X low, Y high, Y low on successive phases. Latch accumulated motion on the initial falling edge and hold the report across the four reads. Accumulate signed host deltas with saturation between reports. These are project choices. The Japanese pin map and timing remain unverified.
