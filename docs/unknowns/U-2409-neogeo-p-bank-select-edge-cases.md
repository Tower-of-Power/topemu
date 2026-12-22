---
system: neogeo
component: "Bank select out of range and the initial window"
question: "What does the window show after a bank-select write that names a bank beyond the ROM, a ROM that is not a multiple of 1 MiB, or a ROM of 1 MiB or less, and what does..."
impact: low
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2409 — Bank select out of range and the initial window

- System — `neogeo`
- Impact — low
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

What does the window show after a bank-select write that names a bank beyond the ROM, a ROM that is not a multiple of 1 MiB, or a ROM of 1 MiB or less, and what does it show after reset?

## Why it matters

Protected cartridges and some homebrew write unusual values; a wrong mapping fetches from the wrong place.

## What the references say

MAME falls back to bank 0 when the window would not fit, ignores the write for ROMs of 1 MiB or less and starts at the second MiB for larger ROMs (`mame@7713cf71:src/mame/snk/neogeo.cpp:1141-1160,1300-1311`). Geolith masks the bank number with a mask covering the populated banks and starts at the second MiB for larger ROMs (`Geolith@b165a0df:src/geo_m68k.c:196-215,1280-1296,1477`).

## How it could be settled

A test cartridge with 2, 3 and 5 MiB images and each out-of-range value, with the window read back; the cartridge's own address decode decides on hardware (S-NG-CART).

## Current implementation choice

MAME's fallback to bank 0 (board reference, plan D1).
