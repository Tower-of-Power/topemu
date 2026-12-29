---
system: arcade
component: "TourVisión cartridge address mirroring"
question: "How do TourVisión's 4-slot buffers map 384 KiB, 512 KiB, and 768 KiB HuCards into 1 MiB?"
impact: medium
impact_note: "512 KiB flat vs split decode and non-power-of-two titles"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6260 — HuCard mirroring (384/512/768 KiB)

## Question

On real TourVisión V1 and V4 cartridge slots, do 512 KiB HuCards mirror **flat** (`2× 512 KiB`) or **split** (`00000–7FFFF` + `40000–7FFFF` repeated twice), and how are 384 KiB and 768 KiB (`raiden`) cards mapped across the 1 MiB `A0–A19` bus?

## Why it matters

MAME's `tourvis.cpp:488–492` maps 512 KiB carts **flat**, whereas TopEmu's retail PC Engine default `Mapper::Linear` uses the Mesen2 **split** decode. Because TourVisión carts contain potted retail HuCards, the upper address-line wiring inside the potted shell and the motherboard's `A19` line determine which decode the CPU actually sees.

## What the references say

MAME `src/mame/pce/tourvis.cpp:477–495` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) maps `0x60000` (384 KiB) as `256 KiB ×2 + 128 KiB ×4`, `0xC0000` (768 KiB) as `768 KiB + upper 256 KiB`, and `0x80000` (512 KiB) flat `×2` (`single-source (MAME)`). `hash/pce_tourvision.xml:17–18` notes all dumped carts are read as 1 MiB and split down to retail sizes. TopEmu `crates/top-cart/src/pce/mod.rs:206–214` matches 384 KiB and 768 KiB, while defaulting 512 KiB to split (`Mapper::Linear`) with `Mapper::LinearFlat512` available as an explicit option.

## How it could be settled

Read the full 1 MiB edge-connector image of an original 512 KiB, 384 KiB, and 768 KiB (`raiden`) TourVisión cartridge and compare both 512 KiB halves.

## Current implementation choice

No driver yet. Plan exposes `Mapper::Linear` vs `Mapper::LinearFlat512` explicitly in `top-arcade-tourvision` config pending dump verification.
