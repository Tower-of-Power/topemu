---
system: arcade
component: "VIA VT83C461 IDE controller"
question: "What do the 16 VT83C461 config registers control, what is the 32-bit PIO halfword order on CoJag's big-endian bus, and what are its PIO wait states?"
impact: high
impact_note: "top-ata VT83C461 model and HDD transfer correctness"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6144 — VIA VT83C461 config registers, 32-bit PIO byte order, and transfer timing

## Question

What are the register definitions of the VIA `VT83C461` 16-byte configuration space (`+0x30..+0x3F`), what is the exact byte/halfword lane ordering of 32-bit PIO reads and writes at CS0 `+0x1F0` across TOM's big-endian 64-bit bus (`F245` buffers), and what PIO cycle timings and wait states does the controller insert?

## Why it matters

Every HDD-based CoJag game boots and streams level video/graphics/audio through `VT83C461` 32-bit PIO. Swapped 16-bit halfwords or wrong byte lanes corrupt every streamed sector, while zero-time PIO breaks Exact-mode streaming cadence.

## What the references say

M5 (`vt83c461.h:16–60`, `vt83c461.cpp:1–98`, `idectrl.cpp:100–204`, `single-source (MAME)`) stores an unknown register at offset 1, an index (`0..15`) at offset 2, and 16 raw bytes at offset 3 without interpreting any bits; on 32-bit CS0 offset 0 accesses, `ide_controller_32_device` issues two 16-bit ATA transfers packing the first into bits 15..0 and the second into bits 31..16 (little-endian word order before MAME's bus-endian swap). No VIA `VT83C461` datasheet was inspected in this study.

## How it could be settled

Locate the VIA `VT83C461` datasheet (or VL-bus IDE controller programming guide), check the `F245` data-lane wiring in TM-405 Chapter 5, and capture `VT83C461` config writes and `IDENTIFY DEVICE` words from GUTS boot.

## Current implementation choice

No driver yet. Plan stores all 16 config bytes in `top-ata`'s `VT83C461` wrapper and tests both 32-bit PIO word orders against known ATA `IDENTIFY` and filesystem headers during M0/M1 bring-up.
