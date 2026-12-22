---
system: a2600
component: cartridge
question: "What status/data does Harmony expose for unsupported commands, failed transfers and a second poll at the exact completion time?"
impact: medium
impact_note: "Persistence and recovery routines use the busy handshake."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1443 — FA2 flash transaction faults

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

What status/data does Harmony expose for unsupported commands, failed transfers and a second poll at the exact completion time?

## Why it matters

Persistence and recovery routines use the busy handshake.

## What the references say

Stella d3b63f6 reports D6 busy and clears the command after a nominal 0.5 or 101 ms (src/emucore/CartFA2.cxx:77–152). Gopher2600 ad4c8d5 has differing command branches and status behavior (hardware/memory/cartridge/mapper_fa2.go:157–259). The command handshake has high confidence. Error handling has low confidence.

## How it could be settled

Measure RAM and status changes against a Harmony or Melody FA2 image with blank flash and fault injection.

## Current implementation choice

Implement the Stella successful-transaction profile using deterministic time and keep host persistence errors observable outside the core.
