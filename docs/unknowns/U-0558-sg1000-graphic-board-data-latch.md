---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "Does the data register hold one sample, or does it follow the pen?"
impact: medium
impact_note: "decides whether a moving pen can change a coordinate between two reads"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0558 — Data latch of the Graphic Board

## Question

1. After a conversion, does `$A000` keep the sampled value until the next axis select write, or does it
   follow the pen?
2. What does it return during a conversion?

## Why it matters

A program can read the register more than once and compare the values, or read it without a new select write.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": the register returns the selected axis, or 0 if the pen is not on the board. It does not say when the value is taken. `single-source`.
- The two emulators disagree. MAME takes the value at the select write and holds it (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:607-608,613-627`). MEKA returns the current position at each read (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:75-80`). `unknown`.

## How it could be settled

On the board, select an axis once, then read `$A000` repeatedly while the pen moves and while it is lifted.

## Current implementation choice

The register follows the pen after the conversion, and keeps the previous value during it (`crates/top-cart/src/sms/tablet.rs:291-299`).
