---
system: snes
component: "ARAM / S-DSP cold state"
question: "What are the realistic cold power-on patterns in 64 KiB ARAM and 128-byte S-DSP register RAM (including $6C readback vs forced internal $E0 reset)?"
impact: low
impact_note: "uninitialized reads on cold boot only."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1556 — Cold power-on ARAM and S-DSP register contents ($6C readback vs $E0 reset)

- System — `snes`
- Impact — low
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §2), S-DSP specification (`crates/top-sdsp/src/lib.rs` §Register / port map), S-SNES-APU #852

## Question

What are the realistic cold power-on byte patterns in the 64 KiB ARAM PSRAM chips and the 128-byte S-DSP register file (including `$6C` `FLG` external readback versus its forced internal `$E0` reset behaviour, and unassigned RAM-backed register holes `$xA`, `$xB`, `$1D`, `$xE`) across hardware revisions?

## Why it matters

Unintended reads of uninitialized ARAM, uninitialized S-DSP voice/echo registers, or `$6C` before the first write can cause non-deterministic behaviour on real hardware (and occasionally seed RNGs or trip buggy drivers that forget to initialize every DSP register).

## What the references say

Mesen2 (`20ba206c`: `Core/SNES/Spc.cpp:25–27`, `Core/SNES/DSP/Dsp.cpp:16–51`) initializes ARAM and `ExternalRegs[0..128]` via `InitializeRam` (configurable `Zero`, `Random`, or `$FF`; `Zero` is required by TopEmu's reference comparison rules in `CLEAN-ROOM.md`), while forcing internal `Regs[$6C] = $E0` on `Reset()` without overwriting `ExternalRegs[$6C]`. ares (`f14ca405`: `ares/sfc/dsp/dsp.cpp:195–213`) fills `apuram` and `registers` with pseudo-random bytes on cold power-on, preserves them across soft reset, and resets its decoded internal structs so `FLG` acts as `$E0` regardless of `registers[$6C]`. Both agree that unassigned register addresses (`$xA`, `$xB`, `$1D`, `$xE`) behave as normal 8-bit R/W register RAM.

## How it could be settled

Cold-boot dump captures (recording statistical distributions only — never committing raw dumps) of ARAM and `$00–$7F` S-DSP registers across `SHVC-SOUND`, `GPM`/`RGB`, and `S-APU` boards.

## Current implementation choice

Deterministic zero-fill of 64 KiB ARAM and external S-DSP register RAM on cold power-on (no RNG inside `top-core`), with internal S-DSP reset state forced to `FLG = $E0` (`reset=1, mute=1, ECEN=1, noise=0`) on both power-on and reset while preserving external `$6C` readback across soft reset (`consensus`).
