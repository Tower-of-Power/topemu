---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "How long does a conversion take, and does an axis select write start or restart it?"
impact: medium
impact_note: "a program that waits for the busy flag can hang, or read the previous axis"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0557 — Conversion time of the Graphic Board

## Question

1. How long does bit 7 of `$8000` stay 1?
2. What starts a conversion: the axis select write, the read of the data, or a free-running sampler?
3. Does a second write during a conversion restart it?

## Why it matters

The program selects an axis, waits and reads. The time limits the drawing speed. The start rule decides whether the value belongs to the selected axis.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": bit 7 means that data is being computed, and the board does not fill the axis data immediately. No time and no start rule. `single-source`.
- MAME documents the busy flag in a comment (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:594`), but its status read returns only the input port of the pen button (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:605-606,641-642`). MEKA always returns 0 in bit 7 (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:71-74`). Neither gives a time. `unknown`.

## How it could be settled

On the board, write the axis select and count the polls until bit 7 becomes 0, with the pen at several positions and with no pen. Write again in the middle of a conversion.

## Current implementation choice

Every select write starts a conversion, also during another one, and the busy flag is 1 until its end (`crates/top-cart/src/sms/tablet.rs:221-232`). The time is a placeholder of one ten-thousandth of a second (`crates/top-cart/src/sms/tablet.rs:170-172`).
