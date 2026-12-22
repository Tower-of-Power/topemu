---
system: a2600
component: cartridge
question: "Which physical devices and TV standards apply to tentative rows, and which scanline window is stable per image?"
impact: medium
impact_note: "A correct mapper can boot with unusable input, incorrect colors, or a clipped display."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1448 — Unverified catalogue presentation and controllers

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which physical devices and TV standards apply to tentative rows, and which scanline window is stable per image?

## Why it matters

A correct mapper can boot with unusable input, incorrect colors, or a clipped display.

## What the references say

The TSV joins exact digests to Stella d3b63f6 and MAME c94e98d, plus historical per-title overrides from Stella 8ab9090. Entries based on static polling patterns, archive markers, market or old crop coordinates carry question marks. Modern Stella uses per-title VCenter or dynamic detection (src/emucore/Console.cxx:843–867). Confidence is medium for explicit properties and low for unverified heuristics.

## How it could be settled

Use title manuals for physical ports and paired captures for selected releases and the explicit PAL60/SECAM cases. Rebase historical crop coordinates to the D4 frame origin.

## Current implementation choice

Use the TSV evidence and support an override. Use adaptive presentation for missing or unqualified absolute windows.
