---
system: a2600
component: "ELF programs: instruction set"
question: "Which instruction set do released ELF programs actually execute: only Armv6-M Thumb, or also Armv7-M, the DSP extension and the single-precision FPU?"
impact: medium
impact_note: "whether the core needs Thumb-2, DSP and an FPU."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3110 — ELF programs: instruction set

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Which instruction set do released ELF programs actually execute: only Armv6-M Thumb, or also Armv7-M, the DSP extension and the single-precision FPU?

## Why it matters

The tier decides whether the core (#1147) stops at Armv6-M plus the Thumb-2 integer encodings or must also carry a bit-exact soft FPU and the SIMD instructions. Building the FPU is the largest single item of the core and no emulator-independent evidence says a title needs it.

## What the references say

The vendor build recipe for every test program compiles `-march=armv6-m` and links `-lgcc` for helpers (hardware firmware repo, `source/ElfTests/*/makefile`; official, vendor source). The hardware runs a Cortex-M4F. Stella interprets a Cortex-M0 subset only and would stop at any 32-bit encoding other than `BL` (`CortexM0.cxx`; single-source). Gopher2600 interprets Armv7-M with Thumb-2, parts of the DSP extension and the FPU (`arm/thumb2*.go`; single-source). No count of ELF titles per architecture was found.

## How it could be settled

Survey released ELF cartridges for the `.ARM.attributes` architecture tag and `-mfloat-abi` (the attribute is stripped by the vendor recipe, so the instruction stream has to be scanned for Thumb-2 and VFP encodings), or ask the homebrew authors for their build flags.

## Current implementation choice

Tiers T0 and T1 are in scope for the core; T2 and T3 are optional and an unimplemented encoding stops the core with `Undefined` (header, "Scope and tiers").
