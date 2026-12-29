---
system: arcade
component: "MC-8123 decryption bus"
question: "Which bus cycles and address ranges undergo MC-8123 decryption, and does the module alter Z80 timing or silicon flags?"
impact: medium
impact_note: "correctness of encrypted fetches, IM 1/2 vectors, and timing"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6221 — MC-8123 cycle classification, range, and timing

## Question

On Sega System E MC-8123 modules:
1. Does decryption apply strictly to ROM reads/fetches, or also to RAM, banked windows, interrupt vectors (IM 1 / IM 2), or I/O?
2. Which exact 12 address bits index the 8 KiB key RAM alongside `/M1`?
3. Are there any wait states or Z80 silicon differences (NMOS vs CMOS `P`-latch glitch on `LD A,I` / `LD A,R`) inside the MC-8123 package?

## Why it matters

Decrypting an unencrypted RAM read, or failing to classify the second byte of a prefixed instruction (`CB`/`DD`/`ED`/`FD`) properly as `/M1` opcode fetch vs immediate operand data read, corrupts execution immediately.

## What the references say

- **V** (Vastheman preservation write-up): states the MC-8123 intercepts Z80 reads/fetches and selects one byte of an 8 KiB battery-backed RAM key using 12 address bits and the `/M1` cycle status (`single-source`).
- **T** (`crates/top-z80/src/lib.rs`, `state.rs`): `top-z80` cleanly distinguishes `CycleKind::Fetch` (`/M1`) from `CycleKind::Read`, and supports `Silicon::Nmos` / `Silicon::Cmos`.

## How it could be settled

Cross-check the observable bus rules against pinned `mamedev/mame` `src/devices/cpu/z80/` / `mc8123` behavioural spec (never copying code or keys) and hardware tests on a surviving MC-8123 module.

## Current implementation choice

No driver yet. Keep MC-8123 strictly outside `top-z80` as a bus-layer wrapper on `CycleKind::Fetch` / `CycleKind::Read`.
