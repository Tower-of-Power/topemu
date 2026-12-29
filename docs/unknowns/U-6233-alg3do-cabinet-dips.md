---
system: arcade
component: "ALG 3DO cabinet DIP switches and test mode"
question: "Do ALG 3DO cabinets carry physical DIP switches, and how is the operator/test menu entered at boot or during play?"
impact: medium
impact_note: "affects DipBank declaration and operator menu verification"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6233 — Physical DIP switches vs NVRAM settings and operator test-mode entry

## Question

Do ALG 3DO arcade cabinets (or the Coyote board) include any physical DIP switch banks (e.g. coinage, free play, difficulty, test mode, violence/region), or are all operator settings stored purely in the 32 KiB SlowBus SRAM via an on-screen menu entered by holding the Service/Test switch?

## Why it matters

`top-arcade::DriverInfo::dips` encodes physical DIP banks into the machine's boot fingerprint (`ARC0`). Incorrectly declaring physical DIPs for software-only settings corrupts identity and operator workflows.

## What the references say

- **Existing emulator references** (cited in `crates/top-machine-tdo/src/pbus.rs:616-619,684-691`, `single-source`) — document Service, Coin, Start, and Holster bits on PBUS (`0x4D` and `0xC0`) but do not document a physical DIP bank or dedicated Test bit distinct from Service.
- **No cabinet service manual** for *Shootout at Old Tucson* or *Orbatak* was reviewed during this study.

## How it could be settled

Inspect the *Shootout at Old Tucson* / *Orbatak* operator manual and Coyote PCB for DIP switches or jumpers, and verify cold-boot vs live press of Service/Test.

## Current implementation choice

No driver yet. Plan assumes an empty physical `DipBank` slice until cabinet documentation confirms physical switches exist.
