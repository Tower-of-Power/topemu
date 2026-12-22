---
system: a2600
component: "ELF direct GPIO and peripherals"
question: "What should happen when a program reads or writes the address, data-in, data-out and mode registers directly, or touches the clock, timer, random-number or flash-size registers a startup library reads?"
impact: medium
impact_note: "direct bus-driving programs."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3119 — ELF direct GPIO and peripherals

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What should happen when a program reads or writes the address, data-in, data-out and mode registers directly, or touches the clock, timer, random-number or flash-size registers a startup library reads?

## Why it matters

The hardware table exports four pointers to the GPIO registers so a program can drive the bus with its own code (prototype bank-switching schemes). Such a program needs a real-time, per-cycle model of the connector. Stella maps none of it and Gopher2600 models the pins only coarsely.

## What the references say

Hardware exports `ADDR_IDR`, `DATA_IDR`, `DATA_ODR`, `DATA_MODER` (official, vendor source). Stella resolves the names to odd values in an unmapped window; Gopher2600 maps a GPIO block at `$4002_0800`, stops byte streaming when it is touched and interrupts the Arm on a read of the address register (`gpio.go`, `memory.go:818-826`). Gopher2600's architecture hook also answers the device id, the flash size and PLL settings of the STM32 and implements a timer and a random-number unit for its PlusCart model (`architecture.go`).

## How it could be settled

Find a released program that uses direct GPIO; build a test that exercises it on hardware.

## Current implementation choice

The four symbols resolve into an unmapped window; any access is the program fault `UnsupportedPeripheral`.
