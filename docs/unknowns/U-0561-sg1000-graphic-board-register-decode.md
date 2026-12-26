---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "Which address ranges reach the three registers?"
impact: low
impact_note: "matters to programs that use other addresses and to the ROM that the ranges hide"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0561 — Register decoding of the Graphic Board

## Question

1. Which address lines select the axis, status and data registers?
2. Does the cartridge ROM answer at the other addresses of `$8000-$BFFF`?
3. What does a read in the select block return?

## Why it matters

With a decode by 8 KiB blocks, no ROM can be visible at `$8000-$BFFF`. If the hardware decodes less, a larger image has data there.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": one address for each register, `$6000`, `$8000` and `$A000`, with the remark that whole ranges are likely usable. `single-source`.
- MAME and MEKA decode the three exact addresses and show ROM at the others (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:601-631`, `ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:67-99`). A comment in MEKA gives the size of the image as 32 KiB (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:64`), against the 8 KiB program that the specification states. `consensus` of the two for the exact addresses, but as an emulator convenience, not as a hardware fact.

## How it could be settled

Trace the address decoder on the cartridge board. Read `$8001`, `$9FFF`, `$A001` and `$BFFF` with a pen on the board and compare them with the registers and with the ROM image.

## Current implementation choice

The 8192-byte GB-800 catalogue entry matches the sweep payload through the hashes in [the board specification](../../crates/top-cart/src/sms/tablet.rs) references 4–6. This identifies the cartridge but leaves the address aliases unmeasured.

Decoding by 8 KiB block: `$6000-$7FFF`, `$8000-$9FFF` and `$A000-$BFFF` (`crates/top-cart/src/sms/tablet.rs:119-126`).
