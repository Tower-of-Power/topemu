---
system: a2600
component: "ELF unsupported host calls"
question: "What do `vcsPla4Ex`, `vcsPlp4Ex`, `vcsWaitForAddress` and `injectDmaData` do on the hardware, and which titles use them?"
impact: low
impact_note: "a few advanced kernels."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3121 — ELF unsupported host calls

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What do `vcsPla4Ex`, `vcsPlp4Ex`, `vcsWaitForAddress` and `injectDmaData` do on the hardware, and which titles use them?

## Why it matters

They exist for the 7800 and for advanced kernels. Stella stops with a fatal error on all four. Gopher2600 implements the first three. The hardware's `injectDmaData` is an empty function marked to do.

## What the references say

Hardware: `vcsPla4Ex` and `vcsPlp4Ex` queue `PHP` and `PLP` respectively, wait for the stack access and drive the low six bits only because the TIA drives the top two; `vcsWaitForAddress` spins until the address matches (`vcsLib.c:596-624, 637-640`; official, vendor source). Gopher2600 follows the first three (`strongarm_vcslib.go:701-745`). Stella: fatal (`VcsLib.cxx:485-509`).

## How it could be settled

Capture a call of each on hardware; find a program that uses them.

## Current implementation choice

All four are unsupported and raise a program fault naming the function.
