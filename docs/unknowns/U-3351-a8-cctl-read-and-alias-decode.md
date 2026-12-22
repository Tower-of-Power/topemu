---
system: a8
component: cartridge
question: "Do DB 32, Express, Diamond and the SDX families latch CPU and ANTIC reads, and which CCTL addresses mirror the Williams latch?"
impact: unrated
impact_note: "A CPU dummy access and a DMA access can otherwise change the next instruction fetch or interrupt an SDX pass-through mapping."
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3351 — DB, Williams and SDX-derived CCTL decode

## Question

Do DB 32, Express, Diamond and the SDX families latch CPU and ANTIC reads, and which CCTL addresses mirror the Williams latch?

## Why it matters

A CPU dummy access and a DMA access can otherwise change the next instruction fetch or interrupt an SDX pass-through mapping.

## What the references say

[Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:1576–1612,2776–2887, decodes those non-Williams boards on writes and mirrors Williams across the page. [Atari800 cartridge.c](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c), cartridge.c:887–959,1044–1064, accepts reads on multiple disputed boards. [MAME A8 cartridge devices at 83e7f7b5](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726/src/devices/bus/a800/cart), williams.cpp:9–156 and sparta.cpp:52–189, models read switching for Express/Diamond/SDX and limited Williams decode. The implementations disagree.

## How it could be settled

With unique bank signatures, step every CCTL address for CPU writes, CPU reads and ANTIC access. Log RD5 and any downstream cartridge selection.

## Current implementation choice

Use Altirra's separate directions and Williams aliases. Keep SDX control forwarding available with its downstream ROM windows blocked.
