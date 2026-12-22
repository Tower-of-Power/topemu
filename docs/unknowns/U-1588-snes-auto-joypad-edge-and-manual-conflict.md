---
system: snes
component: "5A22 auto-joypad"
question: "Does auto-joypad `OUT0` strobe always lead `$4212.0` by 128 master clocks (256-clock pulse) across `5A22` rev 1 and rev 2, and how do exact mid-poll `$4200.0`/`$4016` overlaps behave?"
impact: medium
impact_note: "cycle-accurate controller polling tests and mixed manual/auto-read software."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1588 — Auto-joypad OUT0 strobe lead and manual-conflict edges across 5A22 revisions

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651

## Question

On both `5A22` rev 1 and rev 2 silicon, does the auto-joypad `OUT0` strobe always assert `128` master clocks before `$4212.0` rises (for `256` master clocks total), what is the exact dot/master-clock alignment on `224`-line versus `239`-line overscan modes, and what happens when `$4200.0` is toggled on the exact step-0/step-1/step-2 boundaries or when a manual `$4016`/`$4017` read overlaps an auto-read `/CLK` pulse?

## Why it matters

Test ROMs (including `undisbeliever/snes-test-roms`) and sensitive commercial polling loops can observe `$4212.0`, `JOY1..4` partial shifts, and `OUT0` edge overlaps when enabling auto-read near VBlank start or mixing manual reads with auto-read.

## What the references say

- Mesen2 (`Core/SNES/InternalRegisters.cpp:54-140,287-297`, pin `20ba206`) asserts `OUT0` `128` clocks before `$4212.0` rises (total strobe `256` clocks, total `$4212.0` busy `33 × 128 = 4224` clocks), citing `undisbeliever/snes-test-roms` and `rgalland` 5A22 schematics (`hw-measured` for 4224-clock busy window; `single-source (Mesen2)` for the exact step-0/1/2 emulation state machine).
- ares (`ares/sfc/cpu/timing.cpp:144-194`, `ares/sfc/cpu/io.cpp:131-140`, pin `f14ca40`) asserts `OUT0`, clears `JOY1..4`, and sets `$4212.0 = 1` on the same step `0` (total strobe `128` clocks, total busy `4224` clocks) with an inline note that latching may need to happen one cycle earlier (`single-source (ares)`).

## How it could be settled

Run `undisbeliever/snes-test-roms` auto-joypad timing tests and a logic-analyser capture of `OUT0`, `/CLK1`, and CPU address strobe across `V = 225` / `V = 240` on both `5A22-01` (`1/1/1`) and `5A22-02` (`2/1/3`) consoles.

## Current implementation choice

Follow Mesen2's step-0 early strobe (`256`-clock `OUT0` pulse starting `128` clocks before `$4212.0` rises, `4224`-clock busy window, mid-strobe `$4200.0` updates, and step-3+ disable abort).
