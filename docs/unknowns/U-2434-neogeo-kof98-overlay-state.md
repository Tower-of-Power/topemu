---
system: neogeo
component: "KOF98 overlay across reset and writes"
question: "Does a reset return the KOF98 header overlay to its default state, and do byte writes or other values change it?"
impact: low
impact_note: "KOF98 only; MAME: word writes, state kept across reset"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2434 — KOF98 overlay across reset and writes

- System — `neogeo`
- Impact — low
- Source keys and contract — protection.rs quirks 36-37; S-NG-PROT #843, M-NG epic

## Question

Does a reset return the KOF98 header overlay to the default state, do byte writes at `$20AAAA` or `$20AAAB` change it, and do the other values the game writes (`$00AA` at `$20AAAA`, `$0055` at `$205554`) have an effect?

## Why it matters

The game checks the overlay at several points. A state kept across a soft reset could make the BIOS or the game read the challenge words instead of the header.

## What the references say

MAME keeps the state across reset and takes word writes only. `FBNeo` builds the value from byte writes. Geolith ignores `$205554`. All three agree on the two trigger values and the four returned words.

## How it could be settled

A trace of a real KOF98 cartridge through a reset, or a test ROM that writes the register with bytes and words and reads `$000100`.

## Current implementation choice

MAME: word writes only, `$0090` and `$00F0` act, other values ignored, state kept across reset, default state at power-on.
