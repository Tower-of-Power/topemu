---
system: a2600
component: "Harmony time"
question: "What does the 6507 see when a stall outlasts the space left in the cartridge window?"
impact: high
impact_note: "it fixes the bus pattern of every long call near the window end."
filed_from: "the ARM cartridge implementation (issue #420)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1496 — What the 6507 sees when a stall outlasts the cartridge window

- System — `a2600`
- Impact — high
- Source keys and contract — I-ARMCART (issue #420), `crates/top-a2600/src/cart/tier1/arm.rs`, M-A26 epic #317

## Question

Does the real driver let the 6507 walk off the end of the 4 KiB window while it feeds NOP, and if not, what does it feed instead when a call is longer than the space left in the window?

## Why it matters

A call that owes a few thousand 6507 cycles walks the 6507 forward through the window while it executes NOP. Past `$1FFF` the address leaves the cartridge: A12 is low, the TIA or RIOT answers, and the byte the 6507 takes as an opcode is not ours to choose. The implementation avoids that, so the stall length is exact but the bus pattern near the window end is our own choice.

## What the references say

Neither Gopher2600 nor Stella describes a window end in the passages read; Stella counts no ARM time by default and Gopher2600 feeds NOP pairs without a stated bound (`crates/top-arm/src/harmony.rs`, Model S). Unknown.

## How it could be settled

Log the address bus of a real Harmony across a long CALLFUNCTION that starts near `$1FF0`, or run a probe whose call time exceeds the space left in its bank window.

## Current implementation choice

Past `$1FF0` the cartridge stops feeding NOP and feeds `JMP` to its own address, three cycles per loop, until the account is paid; then the resume `JMP` (`crates/top-a2600/src/cart/tier1/arm.rs`, note 3).
