---
system: lynx
component: "Mikey MAPCTL / SYSCTL1 / HREV"
question: "What are the exact `MAPCTL` readback bits, `MIKEYHREV` values across all Lynx I/II steppings, `SYSCTL1.1 = 0` power-off effects, and cold-reset register defaults?"
impact: medium
impact_note: "Model detection, boot-ROM unmapping, and power-off handling"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2221 — MAPCTL readback, MIKEYHREV revisions, SYSCTL1 power-off, and cold-reset defaults

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What exact readback does `MAPCTL` (`$FFF9`) produce across all Lynx I and Lynx II (Hayato) silicon steppings (especially bits `6..4`), what values does `MIKEYHREV` (`$FD88`) return on every Lynx I / II revision, what are the exact hardware reset values of `SYSCTL1`, palette registers, `IODIR`/`IODAT`, and `MTEST0–2`, and what hardware state is cleared or latched when software clears `SYSCTL1.1` (`POWERON = 0`)?

## Why it matters

Model detection (`MAPCTL` bit 7 inversion and `MIKEYHREV`), boot-ROM overlay transitions, and power-off handling (`SYSCTL1.1 = 0`) rely on exact `$FFF9`, `$FD88`, and `$FD87` semantics.

## What the references say

Gearlynx (`29d44b80`: `src/memory_inline.h:59–65`, `src/memory.cpp:85`, `src/mikey.cpp:695–710,823–827`, `src/mikey_inline.h:97–98,284–298,608–611`) resets `MAPCTL = $00`, returns `MAPCTL` directly on Lynx I and `(MAPCTL | $70) ^ $80` on Lynx II (corroborated by `lynx-page-mode.md:92–99` hardware observations `$03 -> $F3`, `$83 -> $73` on Lynx II vs `$83 -> $83` on Lynx I), returns `MIKEYHREV = $01` (Lynx I) / `$02` (Lynx II), resets `SYSCTL1 = $02` (power on; writing bit 1 clear turns the console off), resets palette bytes to `$FF`, and resets timers/audio/IODIR/IODAT/MTEST0 to `$00`. Felix (`f5a9cda3`: `libFelix/Core.cpp:749–757`, `libFelix/Mikey.hpp:44`, `libFelix/Mikey.cpp:193–194,310–316`) always reads `MAPCTL` high nibble as `$F0` (omitting bit-7 inversion), puts `MIKEYHREV = $01` at `$FD89` (wrong offset), and calls `enterMonitor()` on `SYSCTL1.1 == 0`. Holani (`7871f5cc`: `src/lynx.rs:77`, `src/mikey/mod.rs:607–627`) initializes `MAPCTL` from boot-ROM byte `$1F9`, resets cart shift/counter on `SYSCTL1.1` `0 -> 1`, and leaves `MIKEYHREV` as `$00` (uninitialized register array). MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1661–1662,1715–1732,1824–1827`) returns raw `MAPCTL` and `MIKEYHREV = $01`, and resets cart shift/counter whenever `SYSCTL1.1 == 0`.

## How it could be settled

Reading `$FFF9` (for writes `$00..$FF`), `$FD88`, `$FD89`, and all readable Mikey registers immediately after reset across multiple Lynx I and Lynx II (VLSI and Hayato) boards.

## Current implementation choice

Gearlynx's model: `MAPCTL` resets to `$00`, reads back verbatim on Lynx I and as `(MAPCTL | $70) ^ $80` on Lynx II, and `$FFF8` always maps to RAM; `MIKEYHREV` (`$FD88`) reads `$01` on Lynx I and `$02` on Lynx II; `SYSCTL1` resets to `$02` (`POWERON = 1`) and clearing bit 1 powers off the machine; palette resets to `$FF` and other control/timer/audio/IO registers reset to `$00`.
