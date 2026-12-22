---
system: nes
component: "Family BASIC Keyboard (`HVC-007`)"
question: "What are the exact RC settling durations after `OUT0`/`OUT1` writes, and which multi-key chords produce phantom matrix ghosting without isolation diodes?"
impact: low
impact_note: "fast homebrew scan loops and simultaneous multi-key chords"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1175 — Family BASIC Keyboard (`HVC-007`) parasitic capacitance and matrix ghosting

- System — `nes`
- Impact — low
- Source keys and contract — Family BASIC Keyboard, Data Recorder and Famicom 3D System (`crates/top-io/src/nes_famibasic.rs`), `S-NES-FAMIBASIC` #862, M-NES epic #353

## Question

On a physical Nintendo `HVC-007` Family BASIC Keyboard PCB, what are the exact RC settling durations after `OUT0` row reset and `OUT1` column/row transitions before `$4017` D1–D4 stabilize, and which simultaneous three-or-more-key chords produce phantom (ghost) closures across rows and columns in the absence of per-key isolation diodes?

## Why it matters

Official *Family BASIC* (`v2.0A`/`v2.1A`/`v3.0`) and the FDS BIOS insert explicit CPU delay loops (roughly 12–16 CPU cycles after `$05` reset and ~50 CPU cycles after column selection) before sampling `$4017`. Homebrew polling loops that omit settling delays, or multi-key chords held simultaneously, can observe transient stale bits or rectangular ghost presses on real hardware that instantaneous contact models do not reproduce.

## What the references say

Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`: `Core/NES/Input/FamilyBasicKeyboard.h:61-77,91-117`) and ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`: `ares/fc/expansion/family-keyboard/family-keyboard.cpp:94-227`) both return instantaneous direct-contact states on `$4017` reads with zero RC settling delay and no phantom ghosting (`consensus` for the digital baseline). NESdev wiki (`Family_BASIC_Keyboard`) reports parasitic capacitance delays (~12–16 cycles reset, ~50 cycles column) and diode-free matrix ghosting (`single-source`). Compare TopEmu's SC-3000 matrix ghosting entry (`U-0522`).

## How it could be settled

Run a custom Famicom test ROM on an `HVC-001`/`HVC-101` with a physical `HVC-007` that sweeps the CPU cycle gap between `$4016` writes and `$4017` reads from 4 to 80 cycles across all 9 rows, and logs `$4017` D1–D4 while holding known three-key matrix rectangles.

## Current implementation choice

Follow the Mesen2 and ares consensus: return direct held switch contacts instantaneously on `$4017` D1–D4 with full N-key rollover and no synthetic RC delay or phantom ghost closures.
