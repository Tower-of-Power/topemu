---
system: gb
component: "LCD startup, STAT and LY edge phases"
question: "Where do reported STAT mode, coincidence, IRQ wire and memory gates change relative to CPU samples during LCD startup, HBlank and line 153?"
impact: high
impact_note: "A one-dot error changes the branch taken by wait loops or whether an overlapping STAT source creates an interrupt"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2012 — LCD startup, STAT and LY edge phases

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Where do reported STAT mode, coincidence, IRQ wire and memory gates change relative to CPU samples during LCD startup, HBlank and line 153?

## Why it matters

A one-dot error changes the branch taken by wait loops or whether an overlapping STAT source creates an interrupt.

## What the references say

SameBoy separates mode, comparator and access gates and models line-153 LYC write interactions (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/display.c:523–593,1660–1714,1767–1844,2090–2121,2151–2239, Core/memory.c:294–337,1463–1493). Mooneye records separate LCD-on timing groups for DMG, early CGB and later CGB/AGB (31510e12eea6286d36eea060a6adde755e1067aa, acceptance/ppu/lcdon_timing-GS.s:21–34).

## How it could be settled

Vary enable/disable, LYC and STAT write offsets by a T-cycle around each boundary. Log IF separately from coincidence and read/write VRAM, OAM and CRAM on both speeds.

## Current implementation choice

Follow the edge schedules in PPU §5–8, with the project frame cut in §6 independent of LCD presentation.
