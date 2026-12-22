---
system: a2600
component: "Cortex-M system behaviour of ELF programs"
question: "Does any ELF program rely on exceptions, `SVC`, `PRIMASK`, `SysTick`, the DWT cycle counter, `CPACR` to enable the FPU, an unaligned fault, or on `BX` to an `EXC_RETURN`-like address?"
impact: low
impact_note: "programs with handlers or FPU set-up."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3122 — Cortex-M system behaviour of ELF programs

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Does any ELF program rely on exceptions, `SVC`, `PRIMASK`, `SysTick`, the DWT cycle counter, `CPACR` to enable the FPU, an unaligned fault, or on `BX` to an `EXC_RETURN`-like address?

## Why it matters

The core models none of these. A program that enables the FPU through `CPACR`, reads the cycle counter to time itself or uses a handler would break.

## What the references say

Neither emulator has an exception model; Stella stops on `SVC` and `BKPT` and Gopher2600 panics on `SVC` (`CortexM0.cxx:459-474`, `arm/thumb.go:1839-1842`; consensus). Gopher2600 answers a read of `CPACR` with 0 and a few STM32 identification registers (`architecture.go`). The hardware core allows unaligned `LDR`/`STR` forms (Cortex-M4 guide; official).

## How it could be settled

Scan released images for `SVC`, `CPSID`, writes to `$E000_ED88` and `$E000_1004`.

## Current implementation choice

No exception model; `SVC`, `BKPT` and undefined encodings stop the core; the FPU (if built) is always on; unaligned single accesses are allowed and the multi-register forms fault.
