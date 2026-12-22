---
system: snes
component: "5A22 auto-joypad"
question: "What is the exact master-clock phase of auto-joypad strobe vs HVBJOY.0, and the exact bit outcome of mid-poll $4016/$4017 reads and $4200.0 toggles?"
impact: medium
impact_note: "controller-reading test ROMs and mid-poll manual/auto races."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1510 — 5A22 auto-joypad start phase alignment and mid-poll `$4016/$4017`/`$4200.0` races

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

What is the exact master-clock phase between VBlank entry (`scanline == vdisp, hClock == 0`), the rising edge of the internal auto-joypad `OUT0` strobe, the rising edge of `HVBJOY.0` (`$4212.0`), and the 16 serial clock pulses — and what is the exact bit-level outcome when the CPU reads `$4016/$4017` or toggles `$4200.0` within a few master clocks of an auto-joypad clock edge?

## Why it matters

Controller-reading tests (such as `undisbeliever/snes-test-roms`) and games that toggle `$4200.0` near VBlank start or accidentally read `$4016/$4017` while `HVBJOY.0 == 1` observe exact strobe/shift edge races.

## What the references say

Mesen2 (`20ba206cef5b`: `Core/SNES/InternalRegisters.cpp:54–144`, `SnesControlManager.cpp:113–158`) computes `autoReadClockStart` as the first 256-master-clock multiple at or after `vblank_clock + 130` (dot 32.5), minus `128`, asserts `autoReadStrobe` at step 0 (`t = 0`), raises `HVBJOY.0` and clears `$4218–$421F` at step 1 (`t = 128`), deasserts strobe at step 2 (`t = 256`), and alternates port-read / shift every 128 clocks across steps `3..=34` (allowing `$4200.0` toggles during `0..256` to drive `OUT0` live, and noting in comments that some edge timings may still differ slightly from silicon). `ares` (`f14ca4059b78`: `ares/sfc/cpu/timing.cpp:140–195`) triggers step 0 when `vcounter() == ppu.vdisp() && (counter.cpu & 255) == 0 && hcounter() in 130..=384` (commenting `//TODO: this may need to happen one cycle earlier`), asserts strobe and clears `JOY1–4` together at step 0, and releases strobe at step 1. Both agree that manual `$4016/$4017` reads during active auto-poll emit extra serial clocks to the controller shift register and shift subsequent bits left.

## How it could be settled

Run `undisbeliever/snes-test-roms` auto-joypad timing probes and a custom `$4016/$4017` mid-poll collision ROM with a logic analyzer capturing `OUT0`, `CLK1`, `CLK2`, and `D0/D1` on real 5A22 hardware.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`): 256-clock-aligned start minus 128 clocks, step-0 strobe (`128` clocks before `HVBJOY.0` rises at step 1), step-2 strobe release, 16 paired read/shift steps across `4,224` total busy clocks, and shared wired-OR `OUT0` / shared serial shift clock with manual `$4016/$4017` accesses.
