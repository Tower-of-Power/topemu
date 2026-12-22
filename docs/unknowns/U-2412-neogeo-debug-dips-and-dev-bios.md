---
system: neogeo
component: "Debug DIPs and the development BIOS"
question: "How does the development BIOS use the two debug DIP bytes located through the 32-bit pointer at 00010E of the cartridge header, what does shorting the AES jumper JP1..."
impact: low
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2412 — Debug DIPs and the development BIOS

- System — `neogeo`
- Impact — low
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

How does the development BIOS use the two debug DIP bytes located through the 32-bit pointer at 00010E of the cartridge header, what does shorting the AES jumper JP1 do beyond a 68000 bus error, and does the retail BIOS read the same bytes?

## Why it matters

Games ship with debug code that the bytes unlock. Exposing them to the user is a feature request; exposing them wrongly corrupts game RAM.

## What the references say

FBNeo writes two bytes at the pointer stored at 00010E and at that pointer plus one, whenever its frontend value changes, and clears them at reset (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:141-148,4885-4896`). MAME models JP1 as a bus-error trigger for the development BIOS monitor (`mame@7713cf71:src/mame/snk/neogeo.cpp:1887-1905`). No other reference models the bytes.

## How it could be settled

A trace of the development BIOS and a retail BIOS reading and writing the pointer and the bytes; the dev kit documentation.

## Current implementation choice

Not modelled; the bytes are a debugger feature that writes the guest's RAM through the session gate (plan D10).
