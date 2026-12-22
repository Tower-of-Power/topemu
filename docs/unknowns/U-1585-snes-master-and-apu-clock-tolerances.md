---
system: snes
component: "Clocks / board rows"
question: "Does any software distinguish exact `945/44 MHz` NTSC master clock from `21,477,270 Hz`, and what is the measured APU ceramic-resonator drift distribution across retail PCBs?"
impact: medium
impact_note: "CPU↔APU sync tests, audio pitch, and board-row clock configuration (D3, D4)."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1585 — NTSC master clock rounding and ceramic-resonator APU clock drift

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651 (D3, D4)

## Question

Does any retail title or timing test distinguish the exact NTSC crystal formula `945/44 MHz` (`21,477,272 8/11 Hz`) from Mesen2's truncated integer `21,477,270 Hz`, and what is the measured APU ceramic-resonator frequency distribution across `SHVC-SOUND`, on-board discrete `S-DSP A`, and `S-APU` (`1CHIP` / `SNN-CPU-01`) consoles at cold boot versus thermal equilibrium?

## Why it matters

Epic #651 D3 mandates two exact rational time domains (S-CPU master and APU), and D4 binds the APU clock to named board rows rather than an enhancement slider. Long-running CPU↔APU synchronization tests, audio pitch, and cross-emulator trace comparisons depend on both rates.

## What the references say

- Mesen2 (`Core/SNES/SnesConsole.cpp:181`, `Core/SNES/Spc.h:29`, `Core/Shared/SettingTypes.h:594`, pin `20ba206`) uses integer `21,477,270 Hz` for NTSC and `24,576,000 Hz` (`32,000 Hz × 768`) by default, with an optional sample-rate adjustment (`single-source (Mesen2)`).
- ares (`ares/ares/ares.hpp:67`, `ares/sfc/system/system.hpp:39-40`, `ares/sfc/system/system.cpp:74-81`, pin `f14ca40`) and bsnes v115 use exact `315/88 × 6 MHz = 945/44 MHz` (`21,477,272 8/11 Hz`) for NTSC and `32,040 × 768 = 24,606,720 Hz` for the APU (`consensus` between ares and bsnes v115).
- Community hardware measurements on SNESdev report warmed ceramic resonators clustering around `~32,040 Hz` (`~24.607 MHz`) with unit-to-unit spread roughly `32,000–32,080 Hz` (`hw-measured` informally, no per-PCB distribution table).

## How it could be settled

Measure `X1` and `X2` (or `DOTCK` and `SMPCK` on the expansion port) with a calibrated frequency counter on named `SHVC-CPU-01`, `SNS-CPU-GPM-02`, `SNS-CPU-1CHIP-01`, and `SNSP-CPU-01` boards at power-on and after 30 minutes of operation.

## Current implementation choice

Use exact rational `945/44 MHz` (`21,477,272 8/11 Hz`) for NTSC master clock and exact `21,281,370 Hz` for PAL master clock. Assign nominal `24,576,000 Hz` (`32,000 Hz` S-DSP) to the default board rows (`ntsc-3chip-213`, `pal-3chip-213`) to match Mesen2's default baseline, and expose explicit evidenced warm-resonator rows (`ntsc-3chip-213-32040`, `pal-3chip-213-32040`) at `24,606,720 Hz` (`32,040 Hz` S-DSP) per D4.
