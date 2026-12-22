---
system: snes
component: "Super FX `STOP`/`CACHE` errata"
question: "What are the exact failure windows for `STOP` after a RAM write on MC1/GSU-1 and `CACHE` shortly after modifying `R14`?"
impact: low
impact_note: "guest-fault detection and silicon-exact errata checks."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3025 — Super FX hardware errata: STOP after RAM write and CACHE after R14 write

- System — `snes`
- Impact — low
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

What are the exact cycle windows and observable failure modes for two documented Super FX hardware errata: executing `STOP` immediately after a Game Pak RAM write on MARIO CHIP 1 (and possibly GSU-1), and executing `CACHE` within 4 (10.74 MHz) or 7 (21.48 MHz) cycles of modifying `R14`?

## Why it matters

Homebrew or guest-fault detectors targeting real Super FX cartridges need to know which exact sequences hang MARIO CHIP 1 or corrupt the `R14` ROM prefetch buffer, and whether GSU-1 shares the `STOP` hang.

## What the references say

Mesen2 (`Gsu.Instructions.cpp:6–31`), ares (`instructions.cpp:2–25`), bsnes v115 and MAME 0.289 (`superfx.cpp:855–872`) do not model either erratum: `STOP` completes cleanly even with a pending RAM write buffer, and `CACHE` does not corrupt an in-flight `R14` ROM prefetch (emulator consensus). Fullsnes reports that on MARIO CHIP 1 (and possibly GSU-1, fixed on GSU-2) executing `STOP` without at least 2 cycles after a RAM write hangs the chip, and that executing `CACHE` within 4 cycles (10 MHz) or 7 cycles (21 MHz) of modifying `R14` causes the `R14` read to fail and return garbage on `GETxx` (single-source hardware notes).

## How it could be settled

Test `STW` followed by 0, 1, 2 and 3 `NOP`s before `STOP` on MARIO CHIP 1, GSU-1 and GSU-2 cartridges, and test `IWT R14` followed by 0..8 `NOP`s before `CACHE` + `GETB` at both `CLSR = 0` and `CLSR = 1`.

## Current implementation choice

Follow four-emulator consensus (neither erratum triggers a hang or corrupt read) and keep this entry open for future guest-fault detection or silicon-exact profiling (`crates/top-core/src/snes/chips/superfx.rs`, §3 and §8).
