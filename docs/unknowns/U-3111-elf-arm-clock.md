---
system: a2600
component: "ELF Arm clock"
question: "What Arm clock does a program see and what clock should the emulation run, given that the hardware runs at 168 MHz, Stella at an abstract 300 MIPS and Gopher2600 at 70 MHz?"
impact: medium
impact_note: "the clock word and the deadline margin of every program."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3111 — ELF Arm clock

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What Arm clock does a program see and what clock should the emulation run, given that the hardware runs at 168 MHz, Stella at an abstract 300 MIPS and Gopher2600 at 70 MHz?

## Why it matters

A program may compute loop counts from the clock word in its argument block, and the clock sets how much work fits between two 6507 bus cycles. A slower emulated Arm misses deadlines that the hardware meets, a faster one hides programs that are too slow on the hardware.

## What the references say

Hardware: `SYSCLK` of the STM32F407 is 168,000,000 Hz in the project file and the launcher passes the core clock in the second argument word (hardware firmware repo, `PlusCart.ioc`, `cartridge_emulation_ELF.c`; official, vendor source). Stella: 300 MIPS at one cycle per instruction by default, 50 to 300 in developer settings, and it passes the product as the clock word (`CartELF.cxx`). Gopher2600: a 70 MHz preference shared with its Harmony model (`arm_preferences.go`). All single-source for the emulators.

## How it could be settled

Capture the cycle count of a known loop on a real PlusCart (the DWT cycle counter or a toggled pin) and compare with the model of the core header; measure the real 6507 deadline margin of a kernel that is known to be tight.

## Current implementation choice

`ARM_HZ` defaults to 168,000,000 and is told to the program in the argument block; the core runs the `M4` timing profile. A user option selects the `Unit` profile at 300 MHz (Stella's behaviour).
