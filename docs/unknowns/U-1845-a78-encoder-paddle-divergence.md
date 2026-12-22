---
system: a7800
component: "A7800 Trak-Ball, mouse and paddle divergences"
question: "Are A7800's encoder polarities (Trak-Ball direction lines, ST and Amiga mouse walk order) or its linear paddle timing closer to hardware than the 2600 contracts?"
impact: low
filed_from: "[Atari 7800 I/O specification](../../crates/top-core/src/a7800/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1845 — A7800 Trak-Ball, mouse and paddle divergences

- System — `a7800`
- Impact — low
- Source keys and contract — Atari 7800 I/O specification (`crates/top-core/src/a7800/io.rs`, issue #588), M-A78 epic #535

## Question

Are A7800's encoder polarities (Trak-Ball direction lines, ST and Amiga mouse walk order) or its linear paddle timing closer to hardware than the 2600 contracts?

## Why it matters

Direction would be inverted in games using these devices, and paddle positions would shift.

## What the references say

A7800 drives the Trak-Ball direction lines opposite to Stella and current MAME, walks both mouse sequences in reverse, and raises a paddle input after about 97 CPU cycles per position step (with the right jack's first paddle inverted), which its own comment calls approximate. Stella and MAME agree on the 2600 contracts for the Trak-Ball; the mouse tables are Stella's. Stella and MAME pins and line references are those of the 2600 I/O specification (`crates/top-core/src/a2600/io.rs`, references 1 and 3).

## How it could be settled

Capture a CX22 and both mice on a logic analyser; time paddle charge in 7800 mode with fixed resistors.

## Current implementation choice

Reuse the 2600 contracts unchanged.
