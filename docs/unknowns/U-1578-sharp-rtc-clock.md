---
system: snes
component: "Sharp S-RTC oscillator"
question: "What is the oscillator part and tolerance on the Sharp S-RTC board?"
impact: medium
impact_note: "The nominal clock and divider determine seconds progression in the chip cut."
---
# U-1578 — Sharp S-RTC oscillator

## Question

What is the oscillator part and tolerance on the Sharp S-RTC board?

## Why it matters

The nominal clock and divider determine seconds progression in the chip cut.

## What the references say

A published PCB photo has been identified as a 32.768 kHz tuning-fork crystal
(single-source visual identification). The exact marking and a measured clock
are absent.

## How it could be settled

Record the oscillator marking or measure the RTC clock with a high-impedance
probe. Compare elapsed calendar time to a calibrated reference.

## Current implementation choice

Treat 32.768 kHz as nominal and keep the calendar seed and elapsed emulated
time separate.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
