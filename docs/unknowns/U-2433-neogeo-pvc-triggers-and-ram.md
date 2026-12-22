---
system: neogeo
component: "PVC triggers and RAM state"
question: "Which write addresses trigger the NEO-PVC bank switch and colour conversion, and what does its RAM hold at power-on and after a reset?"
impact: medium
impact_note: "PVC titles; MAME triggers, RAM zero at power-on"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2433 — PVC triggers and RAM state

- System — `neogeo`
- Impact — medium
- Source keys and contract — protection.rs quirks 33-35; S-NG-PROT #843, M-NG epic

## Question

Which write addresses trigger the NEO-PVC bank switch and colour conversion, what does the 8 KiB RAM hold at power-on and after a reset, and what does the banked window read when the base points past the P data?

## Why it matters

The PVC games write the bank bytes and the colour words in fixed sequences. A wrong trigger range changes the bank at the wrong write. The RAM contents at reset decide the first bank and any check the game makes before it writes the RAM.

## What the references say

MAME triggers the bank switch on any word `$2FFFF0..$2FFFFE`, `FBNeo` and Geolith only on `$2FFFF0..$2FFFF3`. Geolith also unpacks on writes to `$2FFFE2..$2FFFE3`. `FBNeo` clears the RAM at init. MAME's reset leaves it unchanged. No reference bounds the base.

## How it could be settled

A test ROM on a PVC cartridge that writes each trigger byte alone and reads the window and RAM back, and a power-on read of the RAM.

## Current implementation choice

MAME: bank switch on any word write `$2FFFF0..$2FFFFE`, unpack on word `$2FFFE0`, pack on words `$2FFFE8` and `$2FFFEA`, RAM zero at power-on and kept across reset. A base past the P data is a `TopEmu` choice: those reads return `$00`, like the zero fill of layout quirk 3 (MAME reads past its buffer).
