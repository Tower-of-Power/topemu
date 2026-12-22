---
system: lynx
component: "LCD optical response"
question: "Which stock panels shipped and what optical rise/fall curves do they exhibit?"
impact: low
impact_note: presentation ghosting only
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2267 — Stock LCD panel type and optical response

- System — `lynx`
- Impact — low
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Which panel technologies and revisions shipped in stock I and II units, and what are their optical rise/fall curves by transition, temperature, bias and viewing angle?

## Why it matters

A credible persistence filter needs measured optical transfer data and panel identification. Core video hashes use digital colour codes.

## What the references say

The Atari schematics and lynx-tests video guide establish LCD wiring and digital timing. The 100 MHz DSLogic traces record signals at Mikey and the LCD, without luminance samples. Atari Lynx Vault and RetroTechCollection describe persistence qualitatively. Gearlynx provides optional frame blending but no measured rise/fall calibration (`platforms/shared/desktop/shaders/ghosting.glsl:22–60`, pin 29d44b8). TFT/IPS replacement kit designations do not identify the stock panels.

## How it could be settled

Record original panel labels and seek their data sheets. Time a photodiode on fixed black↔white and intermediate patches against the LCD clock. Report 10–90% rise and 90–10% fall separately, and include conditions and the actual light curves.

## Current implementation choice

Use normal instantaneous digital presentation as the baseline, without fitted stock-panel constants. Any later persistence uses presentation state and resets its history on load, rewind and run-ahead.
