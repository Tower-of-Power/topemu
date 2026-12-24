---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "What do status bits 6 to 1 read, and what does a write to the data register do?"
impact: low
impact_note: "only a program that uses undocumented bits can see it"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0560 — Undocumented status bits and data writes of the Graphic Board

## Question

1. Are bits 6 to 1 of `$8000` driven, and with which values, or do they float?
2. Does a write to `$A000` have an effect?

## Why it matters

A program that compares the whole status byte would fail with a wrong value. The article lists the data register as readable and writable, so the program may write to it.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": only bits 0 and 7 of the status have a meaning. The effect of a write to `$A000` is unknown. `single-source`.
- MAME and MEKA do nothing on the write (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:628-630`, `ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:97-98`). MAME notes that the effect is not known. MEKA returns 0 in the other status bits (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:71-74`). `unknown`.

## How it could be settled

On the board, read `$8000` after bus cycles with different data. Write different values to `$A000` and compare the time of the conversion and the values of both axes.

## Current implementation choice

The bits read 0 (`crates/top-cart/src/sms/tablet.rs:226-231`). The model has no operation for a data write, so it has no effect (`crates/top-cart/src/sms/tablet.rs:42-48`).
