---
system: gb
component: "Four-Player Adapter (`DMG-07`)"
question: "What does `DMG-07` silicon do on `SIZE == 0` or `SIZE >= 5`, internal-clock (`SC.0 = 1`) collisions, unarmed/late-armed slaves (`SC.7 = 0`), and CGB fast/double-speed links?"
impact: low
impact_note: "Diagnostic probes, *Micro Machines* 1 malformed Ping replies and mixed DMG/CGB sessions"
filed_from: "[Game Boy Four-Player Adapter (`DMG-07`) spec](../../crates/top-core/src/gb/dmg07.rs) (issue #839) on 2026-12-20 (remapped from issue text `U-2065..U-2071`, which were already allocated by `#769` R-LINK)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2078 — DMG-07 invalid SIZE values, internal-clock collisions and unarmed-slave edge cases

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy Four-Player Adapter specification (`crates/top-core/src/gb/dmg07.rs`), issue #839, M-GB epic #742 (remapped from issue text `U-2065..U-2071`, already allocated by `#769` R-LINK)

## Question

On OEM `DMG-07` hardware: (1) what does the MCU do if software sends `SIZE == 0` or `SIZE >= 5` during Ping phase (where `SIZE = 5` produces intermittent `$FF` groups instead of a clean 20-byte Ping-restart indicator)? (2) What exact byte/bit corruption occurs if one or more consoles mistakenly assert internal clock (`SC.0 = 1`) against the hub's `62.66 kHz` `SCK` driver? (3) How does the hub treat a console that fails to re-arm `SC.7 = 1` before the next byte or re-arms mid-byte, and does CGB double-speed (`KEY1.7 = 1`) or `SC.1 = 1` alter external-clock reception?

## Why it matters

Diagnostic test ROMs, buggy titles (*Micro Machines* 1, which sends malformed Ping replies and hangs Player 1 input when plugged into a `DMG-07`), and mixed DMG/CGB sessions can exercise non-standard `SIZE`, late ISR re-arm, or accidental `SC = $81` writes.

## What the references say

Pan Docs (`728441ad5455`, `src/Four_Player_Adapter.md:19–22,120–126`) and `gbdk-gb-4-player` (`44296d1fcd76`, `hardware_data_and_notes/dmg-07 4 player hardware notes.md:45–47`) state that `SIZE` `1..=4` works cleanly, `SIZE = 5` breaks the all-`$FF` restart indicator by emitting intermittent `$FF` groups, and internal clock (`SC.0 = 1`) yields garbage data (`hw-measured`). GBE+ (`4db249feade5`, `src/dmg/dmg07.cpp:479`, `src/docs/technical/DMG_07.txt:49–55`) sets the adapter state to `FOUR_PLAYER_INACTIVE` on internal clock and notes *Micro Machines* 1's malformed Ping sequence. DoubleCherryGB (`6be19af844e7`, `gb_core/cpu.cpp:866–876`) omits `SC` checking entirely during hub transfers. Single-console `SC.7 = 0` (`SOUT = 0`) and dual-master `SC.0 = 1` (`SIN = 1`) rules are already tracked on the console side in `U-2065`.

## How it could be settled

Run a logic-analyzer test ROM on OEM `DMG-07` sweeping `SIZE = 0` and `SIZE = 5..=16`, toggling `SC = $81` on one port while other ports stay at `$80`, delaying `SC = $80` re-arm across a byte boundary, and testing CGB double-speed (`KEY1.7 = 1`, `SC = $82`) in Transmission phase.

## Current implementation choice

Follow `crates/top-core/src/gb/dmg07.rs` §§1–4 and R-LINK §1.5 / §2.1: retain valid `SIZE` in `1..=4` (ignoring `0`, clamping `> 4` to `4`), clock each console bit-by-bit through `GbSerialState::clock_external_bit` (so `SC.7 = 0` seats present `0` / `$00` without shifting or raising `IF.3`, and `SC.0 = 1` seats refuse external `SCK` and shift in `$FF` on their own divider).
