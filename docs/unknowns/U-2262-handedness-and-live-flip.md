---
system: lynx
component: "Handedness and display flip"
question: "When do physical direction readback and active DMA reflect writes to their flip controls?"
impact: medium
impact_note: "guest controls and mid-raster output"
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2262 — LEFTHAND convention and live LCD flip sampling

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Which direction bits do physically named pad directions produce at each LEFTHAND value and across a held-key write on retail boards? At which fetch does an active-display `DISPCTL.FLIP` write change scan direction?

## Why it matters

A held direction must stay coherent when a game flips. A mid-raster flip can change what RAM and palette data are emitted.

## What the references say

The Epyx hardware appendix gives a handedness table tied to its pictured console orientation and `lynx5_display.md:62–86` describes reverse display fetches. Gearlynx uses the convention in `src/input_inline.h:28–137` and reads the flip at initialization and each fetch (`src/lcd_screen_inline.h:86–99,144–189`, pin 29d44b8). Mednafen 1.32.1 uses the opposite conditional relative to its pad inputs (`src/lynx/susie.cpp:2072–2087`). Holani latches display direction at the base reload (`src/mikey/mod.rs:106–109,376–386`, pin 7871f5c). Felix lacks the actual display reversal (`libFelix/DisplayGenerator.cpp:14–21`, pin f5a9cda).

## How it could be settled

Trace a labeled physical Up/Left press held across both LEFTHAND transitions, with a separate asymmetric raster that toggles FLIP near base reload and each DMA boundary. Record input readback, RAM address, nibble order and emitted LCD data.

## Current implementation choice

Use the Gearlynx off/on directional convention and per-fetch flip sampling. Treat the Suzy direction transform as a read of the current held pad level (inferred from the register interface). Rotation remains session presentation and input policy.
