---
system: a2600
component: "ELF feature flags, multicart return and storage"
question: "Which feature flags should a standalone run pass, may `elf_main` return, and should the non-volatile storage calls store anything?"
impact: low
impact_note: "multicart-style returns and saved data."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3123 — ELF feature flags, multicart return and storage

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Which feature flags should a standalone run pass, may `elf_main` return, and should the non-volatile storage calls store anything?

## Why it matters

A program built for a multicart launcher may return to exit; one that uses the storage calls expects its data to persist.

## What the references say

Hardware passes the multicart flag when launched from the menu, and its storage functions do nothing today (`cartridge_emulation_ELF.c:155-160`, `vcsLib.c:649-665`; official, vendor source). Stella passes 0 and does not export the storage functions. Gopher2600 passes the storage flag and keeps the data in a file (`strongarm_support_nv.go`).

## How it could be settled

Ask the format's maintainers which flags the console launcher sets; decide a persistent store with the owner (savestates and the save-file location are product questions).

## Current implementation choice

Flags 0; return from `elf_main` is a fault; storage functions do nothing (as on the hardware).
