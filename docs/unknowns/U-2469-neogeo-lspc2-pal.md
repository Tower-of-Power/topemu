---
system: neogeo
component: "LSPC2 PAL"
question: "What are the PAL timing, flag polarity, timer-stop window and border behaviour of the LSPC2-A2 when its PAL pin is set at reset?"
impact: low
impact_note: "PAL AES only; no cartridge profile ships PAL"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2469 — LSPC2 PAL

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

What are the PAL timing, flag polarity, timer-stop window and border behaviour of the LSPC2-A2 when its PAL pin is set at reset?

## Why it matters

PAL AES consoles and PAL-only software would need it. Issue #975 tracks the later row.

## What the references say

SNK's manual and the wiki disagree on the polarity of the PAL bit in the LSPCMODE read (§5.1). The wiki gives 312 lines, 16 active border lines above and below and a timer-stop bit for the 32 border lines (Display_timing oldid 5920, Framerate oldid 5921, Memory_mapped_registers oldid 9288). MAME models NTSC only and Geolith has no PAL timing. Single-source (wiki and manual).

## How it could be settled

A hardware capture on a PAL AES, or a PAL BIOS and a PAL game run on an oracle that models it.

## Current implementation choice

Documented only. Cartridge profiles ship NTSC.
