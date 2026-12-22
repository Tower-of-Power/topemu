---
system: snes
component: "5A22 DMA/HDMA errata"
question: "What are the exact cycle-level gate triggers for the S-CPU v1 end-of-DMA/HDMA collision crash and the S-CPU-A post-HDMA INIDISP (BBADx=$00) DMA failure?"
impact: medium
impact_note: "Rev 1 and S-CPU-A compatibility hazards and future guest-fault detectors (#967)."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1505 — 5A22 revision DMA/HDMA hardware failures (S-CPU v1 collision and S-CPU-A `INIDISP` post-HDMA DMA bug)

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

What are the exact cycle-accurate silicon trigger conditions and observable register/bus failure modes for: (1) the `S-CPU` Rev 1 (`5A22-01`) end-of-DMA / HDMA collision crash, and (2) the `S-CPU-A` (`5A22-02`, `RDNMI` version `2`) failure where a general-purpose DMA silently transfers 0 bytes (leaving `DASx` unchanged) following an HDMA transfer targeting `BBADx = $00` (`INIDISP`, `$2100`)?

## Why it matters

Homebrew and commercial SNES titles tested only on `S-CPU-B` or `1-CHIP` (`S-CPUN A`) can crash on early `SHVC-CPU-01` (`S-CPU` v1) consoles or silently drop VBlank DMAs on `S-CPU-A` consoles even though `S-CPU-A`, `S-CPU-B`, and `S-CPUN A` all report version `2` in `RDNMI` (`$4210[3:0]`). Accurate characterization also underpins future guest-fault detectors (#967).

## What the references say

Nintendo's official SNES Development Manual (Book I, Chapter 25) warns against general DMA ending concurrently with HDMA on Rev 1 hardware. Community hardware testing (SNESdev Wiki, Marcus Rowe / `undisbeliever`, NESdev forums) confirms that: (a) `S-CPU` v1 crashes or drops HDMA when GPDMA finishes at the exact HDMA trigger window, (b) `S-CPU-A` fixes the v1 crash but suffers a silent GPDMA failure (`0` bytes transferred, `DASx` untouched) after HDMA targeting `BBADx = $00` (`INIDISP`), mitigated by using 2-register mode `$01` targeting `BBADx = $FF` (`$21FF` dummy + `$2100` `INIDISP`), and (c) `S-CPU-B` and `S-CPUN A` fix both bugs. Neither Mesen2 (`20ba206cef5b`) nor `ares` (`f14ca4059b78`) emulates either failure state machine (both emulate clean DMA/HDMA arbitration only; `ares` models Rev 1's `H = 530` refresh and `hdmaSetupPosition` timing).

## How it could be settled

Logic-analyzer captures and systematic phase-sweep test ROMs across verified `S-CPU` (`5A22-01`), `S-CPU-A`, `S-CPU-B`, and `S-CPUN A` boards, sweeping GPDMA termination across every 2-clock offset around HDMA init (`V = 0`) and HBlank HDMA (`H = 1104`), and testing every `BBADx` / channel / timing combination on `S-CPU-A`.

## Current implementation choice

Default TopEmu board rows select `CpuStepping::SCpuB` (version `2`, bug-free DMA/HDMA). Explicit `CpuStepping` enum values distinguish all four steppings so Rev 1 refresh/HDMA timing is preserved and future fault-detector / exact-bug emulation can be added once silicon captures settle the exact gate triggers.
