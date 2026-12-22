---
system: gg
component: "Port decoding"
question: "How do native $00 bits 4–0, $06 reads and the memory/I/O control mirrors vary by revision?"
impact: medium
impact_note: software detection
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0443 — Game Gear status, stereo reads and control mirrors

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

How do native $00 bits 4–0, $06 reads and the memory/I/O control mirrors vary by revision? Which ports remain accessible in GG SMS mode?

## Why it matters

The same low-port write can address stereo, memory selection or nothing. Reading stereo after changing its mask distinguishes an echoed latch from a pulled-up bus.

## What the references say

Sega marks $00 low bits unused and $06 write-only. MacDonald lists even/odd control writes across $07–$3F in native mode and $00–$3F in SMS mode. The wiki lists Stereo in the native $06 read column. [Sega system control](https://www.smspower.org/Development/GGOfficialDocs) (official for access type), [hardware notes §3](https://www.smspower.org/uploads/Development/smstech-20021112.txt), [GG I/O map](https://www.smspower.org/Development/IOPortMapGG) (single-source for each account). MAME associates G-LOC with enabling control mirrors generally, maps exact $3E but questions whether it exists outside SMS mode, and adds $3F only in SMS mode. MiSTer sets the low five status bits on export where ares clears them. `ref: mame@14a711c:src/mame/sega/sms.cpp:366-395`, `ref: mister-sms@bb77fbd:rtl/io.vhd:487-506`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:51-61` (single-source each).

## How it could be settled

Compare twin- and single-ASIC units in both modes. Change $06 to complementary masks before reads. Test exact $3E first in each mode, then try each proposed memory-control alias while observing a WRAM sentinel.

## Current implementation choice

Native demo uses zero low bits at $00, exact $00–$06 and $3E, and $FF for every $06 read. SMS compatibility provisionally hides $00–$06 and accepts exact $3E/$3F writes.
