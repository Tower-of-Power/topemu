---
system: snes
component: "WRIO/RDIO & STAT78"
question: "Does `$4213` read live wired-AND external pull-downs on Port 1/2 Pin 6, and is `$213F.6` forced high or edge-latched when `$4201.7 = 0` without a prior latch?"
impact: low
impact_note: "homebrew I/O probes and `$4201`/`$213F` edge cases."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1594 — WRIO/RDIO ($4201/$4213) open-drain readback and STAT78 ($213F.6) while $4201.7 is low

- System — `snes`
- Impact — low
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651

## Question

When an external device pulls Port 1 Pin 6 (`IOBit`, bit 6) or Port 2 Pin 6 (`IOBit`, bit 7) low while `$4201` has that bit set to `1`, does reading `$4213` (`RDIO`) observe `0` on that bit (true open-drain wired-AND pin readback) without altering the stored `$4201` output latch? Additionally, if `$4201.7` is `0` without a prior `1 → 0` latch transition, does `$213F.6` (`STAT78` external latch flag) read as forced `1` or as the stored latch flip-flop?

## Why it matters

Homebrew probes, Port 1 optical sensors, and edge-case `$4201`/`$213F` tests can observe whether `$4213` reflects external pin levels and whether `$213F.6` is level-forced or edge-latched when `$4201.7 = 0`.

## What the references say

- Fullsnes and SNESdev describe `$4201`/`$4213` as an open-drain I/O port where external devices can pull bits 6 and 7 low to ground (`official` / hardware schematic).
- Mesen2 (`Core/SNES/InternalRegisters.cpp:245`, `Core/SNES/SnesPpu.cpp:1857-1867`, pin `20ba206`) returns the stored `$4201` output latch on `$4213`, returns the stored counter-latch flag on `$213F.6`, and skips clearing that flag when `$4201.7 = 0` (`single-source (Mesen2)`).
- ares (`ares/sfc/cpu/io.cpp:41`, `ares/sfc/controller/controller.cpp:22-25`, `ares/sfc/ppu/io.cpp:172-177`, pin `f14ca40`) returns its stored `$4201` output latch on `$4213` (having light guns temporarily write `$4201` directly) and forces `$213F.6` to `1` whenever `$4201.7 = 0` (`single-source (ares)`).

## How it could be settled

Test on retail `5A22` + `5C78` hardware by pulling Port 1/2 Pin 6 to `GND` externally via a switch while `$4201 = $FF` and polling `$4213`, and by inspecting `$213F.6` after clearing `$4201.7` across soft reset or prior `$213F` clears.

## Current implementation choice

Follow Mesen2's `$4213` and `$213F.6` readback baseline provisionally (`$4213` reflects the resolved I/O state; `$213F.6` returns the latch flag and only clears on `$213F` read while `$4201.7 = 1`).
