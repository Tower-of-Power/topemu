---
system: neogeo
component: "AES crystal and clock phases"
question: "What is the exact frequency of the AES crystal on each console revision, what is its tolerance, and what are the phase relations of the 24, 12, 8, 6 and 4 MHz clocks..."
impact: medium
impact_note: "the AES frame and audio rates, and PAL AES"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2478 — AES crystal and clock phases

- System — `neogeo`
- Impact — medium
- Source keys and contract — LSPC and OPNB cartridge amendments (`crates/top-lspc/src/lib.rs` §9.1, `crates/top-opnb/src/lib.rs` §8.1), S-NG-AV #861, M-NG epic #816

## Question

What is the exact frequency of the AES crystal on each console revision, what is its tolerance, and what are the phase relations of the 24, 12, 8, 6 and 4 MHz clocks that the LSPC derives?

## Why it matters

The AES field rate and every YM and Z80 period scale with it, and the NTSC and PAL consoles use a video PLL with the colour burst.

## What the references say

The wiki gives 24.167829 MHz for the AES and 24 MHz for the MVS, and says the 8 MHz phase is not 50/50 (Clock oldid 9305, Framerate oldid 5921). Geolith reports 59.599484 Hz for the AES and runs it on the MVS master-cycle counts (geo.h:68, geo.c:48-54). MAME runs the AES at 24 MHz (neogeo.cpp:2151-2162). The Neo Geo CD profile uses 24,168,000 Hz.

## How it could be settled

A frequency counter on the AES oscillator pins of each revision and a logic capture of the divided clocks.

## Current implementation choice

AES 24,167,829 Hz, MVS 24,000,000 Hz, the divisors of §9.1 and §8.1.
