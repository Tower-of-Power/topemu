---
system: pcfx
component: "FX-BMP"
question: "What are the FX-BMP aperture, capacities, speed and battery window?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1717 — What are the FX-BMP aperture, capacities, speed and battery window

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

How do cards larger than 128 KiB decode, what does E9000000 show, are accesses at half speed, and what does EA000000 report?

## Why it matters

Homebrew and upgraded cards use larger sizes; software may check the card battery.

## What the references say

- The pinned reference provides 128 KiB mirrored every 256 KiB through E8000000-E9FFFFFF with no wait, and nothing at EA000000.
- PC-FX_Info reports retail cards of 128 KiB, upgraded and test cards up to several MiB, port accesses at half speed, RAM enabled only with address bits 25 and 26 clear, and a battery bit at EA000000-EBFFFFFF that reads 0 in bit 0 when low.

## How it could be settled

Measure access times and read the whole window with a stock card and an upgraded one.

## Current implementation choice

128 KiB, mirrored every 256 KiB, no wait. EA000000 reads as unmapped, which also looks like a good battery to a byte read.
