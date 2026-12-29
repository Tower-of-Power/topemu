---
system: arcade
component: "ALG 3DO light gun PBUS order and bits"
question: "Why do 2-player ALG arcade shooters report Player 2 before Player 1 on PBUS, and are 0x4D byte 1 bits 6:3 identical across all arcade cabinets?"
impact: high
impact_note: "breaks player assignment, coin, service, and holster controls if inverted"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6236 — ALG 3DO 2-player light gun PBUS ordering and `0x4D` button bit assignments

## Question

On real ALG 3DO arcade cabinets wired for two light guns, is Player 2 physically placed ahead of Player 1 on the PBUS daisy chain, and do both guns identically assign `0x4D` byte 1 bits `6:3` (bit 6 = Service, bit 5 = Coin, bit 4 = Start, bit 3 = Holster), or are cabinet-wide inputs (Service, Coin) wired only to one gun pod?

## Why it matters

Reversing pod order swaps Player 1 and Player 2 shots, credits, and HUD positions. Misassigning bits `6:3` can prevent inserting coins, starting games, or entering service mode.

## What the references say

- **MAME `src/mame/misc/3do.cpp`** (`crates/top-machine-tdo/src/pbus.rs:637-642`, `single-source (MAME)`) — emits Player 2 before Player 1 in the PBUS stream for 2-player ALG titles (*Crime Patrol*, *Mad Dog II*, *Shootout at Old Tucson*).
- **Opera libretro `pbus.txt:154-156`** (`crates/top-machine-tdo/src/pbus.rs:639-642`, `single-source (Opera)`) — notes a corresponding ordering quirk where a single connected gun registers as Player 2.
- **Retail GameGun comparison** (`crates/top-machine-tdo/src/pbus.rs:616-619`) — bit 3 acts as Option/Calibration on retail `GameGun` instead of Holster.

## How it could be settled

Capture live PBUS serial packets from a real *Shootout at Old Tucson* cabinet (with Coyote board) while independently pressing P1/P2 Trigger, Holster, Start, Coin, and Service.

## Current implementation choice

No arcade driver yet. Existing `top-tdo/src/pbus_chain/devices.rs:43-47` exposes `LightGun` bits `[Trigger, Service, Coin, Start, Option/Holster]` from bit 0 up, without enforcing an arcade P2-before-P1 swap.
