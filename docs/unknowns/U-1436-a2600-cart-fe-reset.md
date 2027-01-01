---
system: a2600
component: cartridge
question: "Does a cold reset access $01FE on every board revision, and does an arbitrary following byte change the bank using D5 alone?"
impact: medium
impact_note: "With D5 alone, Decathlon fetches an invalid vector from bank 1 when S powers on at $00."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1436 — FE reset and next-cycle data

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Does a cold reset access $01FE on every board revision, and does an arbitrary following byte change the bank using D5 alone?

## Why it matters

With D5 alone, Decathlon can fetch an invalid vector from bank 1. The reset sequence makes three stack cycles below the power-on value of S. When S is $00 the third one is $01FE, and the next byte is the low half of the vector.

## What the references say

Stella d3b63f6 selects with D5 and describes a possible recovery path in Decathlon (src/emucore/CartFE.cxx:49–104). Gopher2600 ad4c8d5 accepts only D7–D5 = 110 or 111 (hardware/memory/cartridge/mapper_scabs.go:139–191). MAME c94e98d suppresses the first trigger at reset (src/devices/bus/vcs/rom.cpp:251–301). The one-cycle lag has high confidence. Cold boot recovery has low confidence.

## What the cartridges say

In Decathlon (SHA-1 `e0d47565df935c064bc4055636f37a0432ab3727`) the low half of the vector is $00 and bank 1 has other data at $FFFC, so a board that took bank 1 from that byte would not start from S = $00. In Robot Tank (SHA-1 `21a3ee57cb622f410ffd51986ab80acadb8d44b7`) the low half is $00 too, and bank 1 has a vector and a program that goes back to bank 0. That program does not tell the two rules apart. The cartridge starts from either bank.

## How it could be settled

Capture address/data, the ROM bank select pin, and the first reset, JSR and RTS sequences on Decathlon and Robot Tank.

## Current implementation choice

Preserve the physical reset bus cycles. Change the bank only when D7 and D6 of the byte are high, and take the bank from D5. Code at $Dxxx and $Fxxx meets that condition. A call through another mirror, such as $1xxx, does not change the bank; no known FE cartridge does that.

The console here powers on with S = $00 (U-1406), and both cartridges start from it (inference, medium). S = $FE and S = $FF are not covered: the byte after $01FE then comes from RAM, and a value of $C0 to $DF there selects bank 1 before the vector. The other values of S do not reach $01FE in the reset sequence.
