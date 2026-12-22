---
system: gb
component: "Four-Player Adapter (`DMG-07`)"
question: "What are the Motorola `402038` oscillator frequency, exact `RATE == $00` cold-boot vs mid-Ping behaviour, unexplained `0.36..2.15 ms` trailing inter-packet add-on, and resonator drift?"
impact: medium
impact_note: "Lockstep packet cadence across *F-1 Race*, *Wave Race*, *Yoshi's Cookie* and *F1 Pole Position*"
filed_from: "[Game Boy Four-Player Adapter (`DMG-07`) spec](../../crates/top-core/src/gb/dmg07.rs) (issue #839) on 2026-12-20 (remapped from issue text `U-2065..U-2071`, which were already allocated by `#769` R-LINK)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2076 — DMG-07 MCU oscillator, RATE == $00 semantics and trailing inter-packet loop delay

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy Four-Player Adapter specification (`crates/top-core/src/gb/dmg07.rs`), issue #839, M-GB epic #742 (remapped from issue text `U-2065..U-2071`, already allocated by `#769` R-LINK)

## Question

Inside the OEM Nintendo `DMG-07` Four-Player Adapter (Motorola mask-ROM MCU marked `402038`), what is the exact resonator/oscillator frequency and divider generating the ~`62.66 kHz` (`~15.95 µs`) `SCK` burst clock, what does `RATE == $00` do on cold boot versus after a non-zero `RATE`, what firmware loop produces the unexplained `0.36..2.15 ms` trailing inter-packet add-on when `SIZE × 4` burst time exceeds `17 + (RATE & $0F)` ms, and does resonator drift (`±0.5%`) relative to the four consoles' quartz crystals affect any retail title?

## Why it matters

`DMG-07` titles pace their lockstep simulation frames from the adapter's Ping and Transmission packet cadence (*F-1 Race*, *Wave Race*, *Yoshi's Cookie*, *Top Rank Tennis*, *F1 Pole Position*). An inaccurate divider or missing burst/gap model shifts frame pacing or triggers serial timeouts in tight homebrew/retail polling loops.

## What the references say

Saleae logic-analyzer captures in `gbdk-gb-4-player` (`44296d1fcd76`, `hardware_data_and_notes/dmg-07 4 player hardware notes.md:62–92` and `logic_analyzer_captures/*.sal`) and Pan Docs (`728441ad5455`, `src/Four_Player_Adapter.md:44–118`) measure a constant `15.95 µs` (`62.66 kHz`) `SCK` period (~`128 µs`/byte), `1.42–1.43 ms` Ping inter-byte gaps, `12.20–12.29 ms` base Ping inter-packet gaps plus `1.0 ms × (RATE & $0F)`, Transmission inter-byte gaps of `0.887 + 0.106 × (RATE >> 4)` ms (with individual captures showing `0.881 + ~0.1051 × (RATE >> 4)` ms), a minimum Transmission period of `17 + (RATE & $0F)` ms, and an unexplained `0.36..2.15 ms` trailing add-on when burst duration exceeds that minimum, while noting `RATE == $00` is a no-op that does not change speed (`hw-measured`). DoubleCherryGB (`6be19af844e7`, `gb_core/linkcable/dmg07.cpp:349–442`) hardcodes 16 Saleae-measured `(byte_gap, packet_gap)` pairs (showing `383 µs` above the inter-byte gap for both `SIZE=3, $85` and `SIZE=4, $FF`, and `881 µs / 1,864 µs` for *F1 Pole Position* with `RATE = $00`). GBE+ (`4db249feade5`, `src/dmg/dmg07.cpp:542`) uses an older flat `4,194,304 / (6 * RATE + 512)` bps model without burst/gap separation. The Motorola `402038` mask ROM has not been dumped.

## How it could be settled

Dump and disassemble the Motorola `402038` mask ROM or probe the onboard resonator with a frequency counter alongside Saleae captures sweeping `RATE = $00` before and after non-zero `RATE` values across `SIZE = 1..=4` and measuring the exact `0.36..2.15 ms` trailing gap function.

## Current implementation choice

Exact integer `2^24 Hz` `GbTimebase` formula per `crates/top-core/src/gb/dmg07.rs` §6: `268` ticks/bit (`2,144` ticks/byte), Ping gap `206,192` ticks default or `204,682 + lo × 16,777` ticks after non-zero `RATE`, Transmission inter-byte gap `14,781 + hi × 1,764` ticks, and inter-packet gap `max(min_period - burst, inter_byte + 6,426)` ticks on a single shared `2^24 Hz` clock.
