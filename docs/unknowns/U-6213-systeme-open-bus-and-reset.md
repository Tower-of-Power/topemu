---
system: arcade
component: "System E bus and reset"
question: "What do unclaimed memory/I/O reads return, and which devices receive board /RESET and /BUSREQ?"
impact: low
impact_note: "open-bus probes and warm/cold reset behaviour"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6213 — Unclaimed reads and /RESET /BUSREQ fan-out

## Question

What byte value do unclaimed Z80 memory reads and I/O port reads return on System E (e.g. `$FF` pull-ups vs last opcode fetch like retail SMS1 U-0440), and which chips/latches are cleared by board `/RESET`? Is `/BUSREQ` unused or driven by any peripheral?

## Why it matters

Software probing absent peripherals or relying on reset-time latch clearing observes open-bus reads and reset fan-out.

## What the references say

- **S** / **T** (`crates/top-sms/src/decode.rs`): retail SMS1 returns the last fetch on tested `IN A,(n)` reads (U-0440); SMS2 and Mark III models in MAME return `$FF`.
- No System E-specific open-bus measurement or `/RESET` fan-out trace was reviewed in this study (`unknown`).

## How it could be settled

Inspect pinned `segae.cpp` reset/read handlers and schematics; run a port/memory probe on System E hardware.

## Current implementation choice

No driver yet. Provisional default for unmapped reads is `$FF` until measured.
