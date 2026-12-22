---
system: snes
component: "Reset vs power"
question: "Which `5A22`, `5C77`/`5C78`, `S-DSP`, and live-powered controller peripheral states survive a Reset button press versus resetting?"
impact: medium
impact_note: "soft-reset test ROMs and commercial games relying on preserved state across Reset."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1595 — Soft-reset preservation boundaries across 5A22, PPU, S-DSP, and live-powered peripherals

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651

## Question

Exactly which registers and latches survive a Reset button press (`/RESET` asserted with `+5V` uninterrupted) versus resetting to fixed values across `5A22` (`$4201`, `$4202–$4206`, `$4207–$420A`, `$420D`, `$4218–$421F`, `$4300–$437F`, `$2181–$2183`), `5C77`/`5C78` (PPU registers beyond `$2100` forced blank and OAM internal latches), `S-DSP` (register RAM outside `FLG`), and connected controller peripherals (`SNS-016` Mouse sensitivity, Super Scope turbo, Justifier active flip-flop)?

## Why it matters

Soft-reset test ROMs, anti-piracy/high-score preservation routines, and reset-recovery bugs in commercial games depend on what is preserved versus cleared when the user presses Reset instead of cycling power.

## What the references say

- Both Mesen2 (`Core/SNES/SnesConsole.cpp:83-105`, `InternalRegisters.cpp:29-51`, `SnesDmaController.cpp:25-51`, `SnesPpu.cpp:48-83`, `Spc.cpp:66-105`, `Dsp.cpp:40-55`, pin `20ba206`) and Fullsnes preserve WRAM, VRAM, OAM, CGRAM, ARAM, and `$4300–$437F` DMA parameters across soft reset (`consensus` on RAM and DMA parameters). Mesen2 also preserves `$4201`, `$4207–$420A`, `$420D`, `$2181–$2183`, `JOY1..4`, ALU registers, and non-blank PPU registers across soft reset (`single-source (Mesen2)`).
- ares (`ares/sfc/cpu/cpu.cpp:91-114`, `ares/sfc/ppu/ppu.cpp:95-218`, `ares/sfc/dsp/dsp.cpp:198-216`, pin `f14ca40`) preserves WRAM, VRAM, CGRAM, ARAM, and DSP registers across soft reset, but resets its 5A22 internal I/O registers, DMA channels (`$4300–$437F` to `0`), OAM, and several PPU registers (`single-source (ares)`).
- On real hardware, the Reset button does not interrupt `+5V` on Controller Port Pin 1, so external controller microcontrollers retain their internal state (e.g. Mouse sensitivity) unless software re-initializes them.

## How it could be settled

Run a ca65 sentinel ROM on retail `SHVC-CPU-01`, `SNS-CPU-GPM-02`, and `SNS-CPU-1CHIP` consoles that writes distinct non-default values to every readable register and RAM space, prompts for a physical Reset press, and dumps every readable state immediately after the reset vector.

## Current implementation choice

Follow Mesen2's soft-reset preservation semantics as baseline (preserving WRAM, VRAM, OAM, CGRAM, ARAM, `$4300–$437F`, `$4201`, `$4207–$420A`, `$420D`, `$2181–$2183`, and non-blank PPU registers while clearing `$4200`/`$420B`/`$420C`, forcing `$2100.7 = 1`, resetting S-SMP to IPL with ports cleared, and forcing S-DSP `FLG = $E0`). Preserve live controller peripheral internal state across soft reset and re-initialize on power cycle.
