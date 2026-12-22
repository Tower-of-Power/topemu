---
system: gb
component: "CH3 wave RAM corruption"
question: "Which DMG, MGB, SGB and SGB2 revisions apply bitwise majority corruption to the source block's first byte on CH3 retrigger versus plain block copy or non-deterministic corruption?"
impact: low
impact_note: "pre-CGB CH3 retrigger corruption tests and titles retriggering without DAC-off"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2033 — DMG/MGB wave RAM retrigger corruption variants and unit dispersion

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

When CH3 is retriggered on a pre-CGB console during the 2 MHz cycle immediately preceding a Wave RAM fetch, which DMG/MGB/SGB/SGB2 revisions perform bitwise majority corruption on the source block's first byte before copying it to `$FF30–$FF33`, which perform a plain block copy, and which exhibit non-deterministic behavior?

## Why it matters

Blargg's `dmg_sound/10-wave trigger while on` and titles that retrigger CH3 without stopping its DAC first (such as *DuckTales*) rely on DMG wave corruption; source-byte majority mutation also alters bytes in `$FF34–$FF3F`, which differs from the plain-copy model.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:2004–2039`) documents hardware measurements on DMG and MGB where, for offsets `>= 4` on DMG (and all offsets on MGB), the first byte of the aligned 4-byte source block is overwritten with the bitwise majority `(a & b) | (a & c) | (b & c)` of `$FF30`, the aligned block start, and the fetched byte before copying the 4-byte block into `$FF30–$FF33`; it notes that some DMG-B units do a plain copy and most MGB/SGB2 units are non-deterministic while Game Boy Light is deterministic. Pan Docs (`728441ad`: `src/Audio_details.md:210–213`), Gambatte (`c29be25d`: `libgambatte/src/sound/channel3.cpp:62–70`), mGBA (`568c431e`: `src/gb/audio.c:366–375`), and ares (`f14ca405`: `ares/gb/apu/wave.cpp:25–37`) implement only the plain single-byte (`offset < 4`) or plain 4-byte block copy (`offset >= 4`) without modifying the source block.

## How it could be settled

Running all 8 bit-combination probes across offsets 0..15 on multiple labeled DMG-0/A/B/C, MGB, SGB, and SGB2 dies to catalog the revision mapping and confirm whether any DMG-B revision lacks the majority mutation.

## Current implementation choice

SameBoy's DMG/MGB corruption rule (single-byte copy for `offset < 4` on DMG; majority mutation of the source block's first byte plus 4-byte block copy for `offset >= 4` on DMG and all offsets on MGB) is adopted as the `single-source (SameBoy)` contract; CGB and AGB do not corrupt Wave RAM on retrigger (`consensus`).
