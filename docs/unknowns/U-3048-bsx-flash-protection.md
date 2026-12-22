---
system: snes
component: "BS-X MCC write gating and flash block protection"
question: "How do MCC $0C, MCC $0D and pack block locks interact on program, erase and reset, and which lock bits persist through power loss?"
impact: high
impact_note: "A protection mismatch can let a test write alter persistent data or wrongly reject a legitimate write."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3048 — BS-X MCC write gating and flash block protection

- System — snes
- Impact — high
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

How do MCC $0C, MCC $0D and pack block locks interact on program, erase and reset, and which lock bits persist through power loss?

## Why it matters

A protection mismatch can let a test write alter persistent data or wrongly reject a legitimate write.

## What the references say

Mesen2 [2] latches the MCC bits without write gating or block lock. ares and bsnes [3][4] distinguish writes reaching the pack from write protection and model command-driven locks. The hardware notes [7][13] discuss /WP and differ on attribution and erase behavior. Reset state, timing and retention remain unknown.

## How it could be settled

Probe the physical write and /WP lines using sacrificial synthetic pack contents. Compare lock and erase behavior across each control combination and a cold boot.

## Current implementation choice

Retain the Mesen2 compatibility baseline in note 6 and keep imported images immutable. Hardware-backed protection requires its own measurements.
