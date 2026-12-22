---
system: snes
component: "Super Multitap"
question: "On a physical Hudson `MP5` with `OUT0 = 1`, what is `D0` (`$4017.0`) and does the multitap gate `/CLK` away from sub-ports (e.g. a Mouse behind a multitap)?"
impact: low
impact_note: "multitap detection and mixed-peripheral sub-port setups."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1590 — Super Multitap strobe-high D0 state and sub-port clock gating

- System — `snes`
- Impact — low
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651 (D11)

## Question

On a physical Hudson Soft Super Multitap (`MP5`) when `OUT0` (strobe) is high (`1`), what exact level appears on `D0` (`$4017.0`) — always `0`, or the live `B` button of the selected even sub-port — and does the multitap gate `/CLK` away from sub-ports while `OUT0 = 1` (preventing a Mouse attached to a sub-port from cycling sensitivity during multitap detection)?

## Why it matters

Games probe `$4017` while `OUT0 = 1` to detect a Super Multitap (`$4017.1 = 1`). Sub-port clock gating while latched affects mixed setups (e.g. a Mouse behind a multitap) and exact hardware parity.

## What the references say

- Both Mesen2 (`Core/SNES/Input/Multitap.cpp:25-28`, pin `20ba206`) and ares (`ares/sfc/controller/super-multitap/super-multitap.cpp:16`, pin `f14ca40`) return `0x02` (`D1 = 1, D0 = 0`) when `OUT0 = 1` (`consensus`).
- However, Mesen2 (`Multitap.cpp:21-28`) reads the selected sub-ports before checking whether strobe is high to return `$02`, which delivers a read clock to those sub-ports while strobe is high (`single-source (Mesen2)`), whereas ares (`super-multitap.cpp:16`) returns `$02` immediately without clocking sub-ports (`single-source (ares)`).
- Fullsnes notes that `D1 = 1` during strobe-high detection is the documented Hudson MP5 signature, while behaviour of `D0` and non-pad devices on sub-ports is rarely tested on hardware.

## How it could be settled

Probe `$4017` while holding `$4016.0 = 1` on a physical Hudson Soft Super Multitap with a standard pad holding `B` and with an `SNS-016` Mouse connected to sub-port 1, inspecting both `$4017.0` and whether the Mouse's sensitivity increments.

## Current implementation choice

Return `D1 = 1, D0 = 0` (`$02` in bits `1:0`) when `OUT0 = 1`, following the Mesen2/ares consensus, and gate sub-port clocking consistently with the chosen Stage 2 implementation cut (tracking any sub-port Mouse interaction against hardware later).
