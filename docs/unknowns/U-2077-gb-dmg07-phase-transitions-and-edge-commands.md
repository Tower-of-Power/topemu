---
system: gb
component: "Four-Player Adapter (`DMG-07`)"
question: "Can P2–P4 set `RATE`/`SIZE` or send `$AA`/`$FF`, how do unaligned `$AA`/`$FF` and repeating non-`$FF` patterns behave, what fills packet 0, and does `RATE` survive soft Ping restart?"
impact: medium
impact_note: "Multi-console start/exit authority and packet-0 discard semantics"
filed_from: "[Game Boy Four-Player Adapter (`DMG-07`) spec](../../crates/top-core/src/gb/dmg07.rs) (issue #839) on 2026-12-20 (remapped from issue text `U-2065..U-2071`, which were already allocated by `#769` R-LINK)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2077 — DMG-07 phase-transition authority, unaligned commands and initial Ping-residual packet

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy Four-Player Adapter specification (`crates/top-core/src/gb/dmg07.rs`), issue #839, M-GB epic #742 (remapped from issue text `U-2065..U-2071`, already allocated by `#769` R-LINK)

## Question

On OEM `DMG-07` hardware: (1) can Seats B–D (Players 2–4) overwrite `RATE` or `SIZE` during Ping phase or only Seat A (Player 1), and can any connected seat initiate `4 × $AA` / `3 × $AA + $00` or `3..4 × $FF`? (2) What exact bytes and cadence occur when `$AA` or `$FF` arrives unaligned mid-packet, and do other repeating 3-byte patterns (such as `$A5` or `$01`) trigger unexpected resets? (3) What exact bytes occupy the first Transmission broadcast packet after `4 × $CC` (residual Ping memory)? (4) Does a soft `$FF` restart restore default power-on `RATE` or retain the previous `RATE` in the restarted Ping phase?

## Why it matters

Homebrew and licensed games differ in whether they send 3 or 4 `$AA`/`$FF` bytes, whether non-P1 consoles can trigger game start or exit (*Den of Snakes* allows any connected console to start), and whether they discard only the first Transmission packet.

## What the references say

Pan Docs (`728441ad5455`, `src/Four_Player_Adapter.md:137–179,226–285`) and `gbdk-gb-4-player` (`44296d1fcd76`, `hardware_data_and_notes/dmg-07 4 player hardware notes.md:20–53`) observe that any connected player may send `$AA` (provided Player 1 is connected) or `3..4 × $FF` to restart Ping, that unaligned `$FF` can cause garbled data and an altered byte gap, that repeating `3 × $A5` or `3 × $01` appeared to trigger an unexpected reset in testing, and that packet 0 after `$CC` contains Ping-derived residual bytes (e.g. `$AA, $00, $00, $D6` in Pan Docs). Shonumi's `DMG_07.txt` (`4db249feade5`, lines 113–193) and DoubleCherryGB (`6be19af844e7`, `gb_core/linkcable/dmg07.cpp:176–302,445–520`) restrict `RATE`, `SIZE`, `$AA`, and `$FF` handling to Player 1, accept 3× `$AA` + `$00`, zero-fill packet 0, and reset Ping timing/status on soft `$FF` restart.

## How it could be settled

Run a custom 4-console DMG test ROM with a logic analyzer attached to an OEM `DMG-07`: send `RATE`/`SIZE`/`$AA`/`$FF` exclusively from P2–P4, inject `$AA`/`$FF` at every byte offset `0..15`, transmit repeating `$A5`/`$01` payloads, capture packet 0 after varied Ping payloads, and measure Ping inter-packet delay immediately after a soft `$FF` restart from `RATE = $AF`.

## Current implementation choice

Follow `crates/top-core/src/gb/dmg07.rs` §§2–5: Seat A owns `RATE`/`SIZE`; any Ping-connected seat (while Seat A is connected) may trigger `$AA` (3+ `$AA`, with optional `$00` 4th byte) or `$FF` (3+ `$FF`); packet 0 initializes deterministically to `$00`; soft `$FF` restart clears presence and restores power-on Ping cadence without garbling.
