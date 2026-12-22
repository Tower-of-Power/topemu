---
system: snes
component: "Super Scope"
question: "How long does the IR receiver window latch `IOBit` (~85 ms vs continuous vs Fire/Cursor), is Fire masked when offscreen, when does Noise assert, and what is the CRT H/V offset?"
impact: medium
impact_note: "Super Scope aiming calibration, offscreen shots, and button reporting."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1592 — Super Scope IR transmission window, latch gating, Fire offscreen masking, Noise bit, and CRT offset

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651, P-SNES-PERIF #941

## Question

On a physical Nintendo Super Scope (`SNS-013`/`SHVC-013`), (1) how long does the IR receiver keep latching Port 2 `IOBit` after a Fire or Cursor press (~85 ms / 5 frames, or continuously while onscreen), (2) does the Scope suppress the Fire bit (bit 0) when aimed offscreen, (3) under what exact conditions does the Noise flag (bit 7) assert, and (4) what is the nominal optical/receiver H/V counter offset relative to rendered pixel coordinates on a stock CRT?

## Why it matters

Light-gun games (*Super Scope 6*, *Yoshi's Safari*, *Battle Clash*) read `$213F.6`, `$213C`/`$213D`, and the 16-bit serial status word to distinguish offscreen shots, cursor tracking, and aim calibration.

## What the references say

- Mesen2 (`Core/SNES/Input/SuperScope.h:47-105`, `Core/SNES/SnesPpu.cpp:1655-1676`, pin `20ba206`) triggers a PPU H/V latch only when Fire or Cursor is pressed (onscreen), applies offset `(X + 10, max(0, Y - 3))`, leaves Fire unmasked when offscreen, and always sets Noise (bit 7) to `0` (`single-source (Mesen2)`).
- ares (`ares/sfc/controller/super-scope/super-scope.cpp:36-119`, pin `f14ca40`) and bsnes v115 pulse `IOBit` on every frame when onscreen regardless of buttons at dot `X + 24`, line `Y`, mask Fire with `!offscreen`, and always set Noise to `0` (`consensus` between ares and bsnes v115).
- Fullsnes and SNESdev describe an ~85 ms (~5-frame) IR active window after Fire/Cursor commands and define bit 7 as ambient IR noise / garbage transmission (`official` / community hardware notes).

## How it could be settled

Capture Port 2 Pin 6 (`IOBit`) and serial `D0` on a real `SNS-013` / `SHVC-013` aimed at a calibrated CRT test pattern (white box at known `(X, Y)` and offscreen) while pressing Fire, Cursor, Turbo, and Pause.

## Current implementation choice

Follow Mesen2's baseline for Stage 2 (`#941`): gate H/V latch requests on Fire or Cursor while onscreen, leave Fire unmasked by offscreen, report Noise as `0`, and make the exact pixel-to-dot offset (`+10/-3` in Mesen2 vs `+24/0` in ares) documented and fixture-checked.
