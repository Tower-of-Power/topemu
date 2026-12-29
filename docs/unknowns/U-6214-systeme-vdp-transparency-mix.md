---
system: arcade
component: "System E dual-VDP mixer"
question: "Which exact signal from the Front 315-5124 selects transparency to reveal the Back 315-5124?"
impact: high
impact_note: "core dual-layer visual correctness for every game"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6214 — Front/back 315-5124 transparency and priority mixing

## Question

On Sega System E, what exact condition makes a Front 315-5124 pixel transparent so the Back 315-5124 shows through? Specifically:
1. Does transparency key on palette **entry 0** (`CRAM[0]`), either BG palette entry 0 (`CRAM[0]` / `CRAM[16]`), the `R7` backdrop index, or an **RGB colour match** against the Front chip's output?
2. How do `R1.D6` (display disabled), `R0.D5` (left 8-pixel column mask), and vertical overscan/border lines (`192..261`) composite?
3. Are there any per-game or register-controlled layer-order swaps (Back over Front), or is Front always on top?

## Why it matters

A retail 315-5124 outputs only RGB222 pins with no separate palette-index bus unless a dedicated pin/compare is used. Getting the transparency key wrong hides backgrounds, sprites, or left-column masks across every System E title.

## What the references say

- **N** (Nicole Express): states System E overlays one 315-5124 on top of the other with the top VDP's background/palette-0 colour acting as transparent (`single-source`).
- **T** (`crates/top-vdp/src/sms/render.rs:943–956`): `mode4_signal` emits only `VideoSignal::Active(cram[idx])` / `Border(cram[idx])`, discarding palette index and layer metadata.

## How it could be settled

Inspect pinned `segae.cpp` video-update compositing (`screen_update`) and trace the RGB mux / comparator IC on a real System E PCB (or logic-analyser test varying `CRAM[0]`, `CRAM[16]`, `R7`, `R0.D5`, and `R1.D6` independently).

## Current implementation choice

No driver yet. Plan a side-effect-free rich dot query (`Mode4Dot`) on `top-vdp` exposing palette index, layer source, `R1.D6`, and `R0.D5` so the board mixer implements the exact hardware rule once verified.
