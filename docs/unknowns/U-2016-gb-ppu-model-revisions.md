---
system: gb
component: "PPU revision and specimen differences"
question: "Which remaining differences are tied to the CPU marking, boot configuration or physical specimen for DMG-0/A/B/C, MGB, CGB-0 through E, and later AGB hosts?"
impact: medium
impact_note: "A single profile can hide behaviour changes in mode-3 sampling, OAM DMA corruption or LCD restart on real handhelds"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2016 — PPU revision and specimen differences

- System — `gb`
- Impact — medium
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which remaining differences are tied to the CPU marking, boot configuration or physical specimen for DMG-0/A/B/C, MGB, CGB-0 through E, and later AGB hosts?

## Why it matters

A single profile can hide behaviour changes in mode-3 sampling, OAM DMA corruption or LCD restart on real handhelds.

## What the references say

SameBoy only names DMG-B/C, MGB, CGB-0 through E and AGB-A as usable profiles (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/model.h:11–39). It documents specimen variation in OAM and distinguishes AGB frame retention (Core/memory.c:67–74,174–247 and Core/display.c:2183–2208). Mealybug measures the early/late CGB SCY split (70e88fb90b59d19dfbb9c3ac36c64105202bb1f4, the-comprehensive-game-boy-ppu-documentation.md:46–54).

## How it could be settled

Repeat the profile-sensitive PPU and DMA phase probes on marked boards, log the boot firmware hash and CPU revision, and retain separate traces for multiple specimens per revision.

## Current implementation choice

Keep the model and speed options in PPU §12. Use DMG-B for DMG-0/A and AGB-A as the starting AGB profile.
