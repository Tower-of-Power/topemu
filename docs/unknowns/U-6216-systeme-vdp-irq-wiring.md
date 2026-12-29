---
system: arcade
component: "System E dual-VDP interrupts"
question: "Do both 315-5124 /INT pins drive the Z80 /INT line, or does only one VDP generate interrupts?"
impact: high
impact_note: "frame/line IRQ service and hang prevention"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6216 — Dual VDP /INT wiring and acknowledgement

## Question

Are both 315-5124 `/INT` pins wired-AND onto the Z80 `/INT` input, does only one VDP (e.g. Front or Back) connect to Z80 `/INT`, or does a board register gate/mask each chip's interrupt?

## Why it matters

With wired-AND `/INT`, a pending line or frame interrupt on *either* VDP keeps Z80 `/INT` asserted until that specific chip's status port (`$BF`) is read. Modeling only one VDP (or the wrong one) misses line-split IRQs or hangs interrupt-driven code.

## What the references say

- No source inspected directly during this study established the exact `/INT` PCB trace for both 315-5124 chips (`unknown`).
- **S** / **T** (`crates/top-vdp/src/sms/raster.rs:380–388`): retail 315-5124 has a level-sensitive active-low `/INT` output shared by frame and line requests, cleared by reading that chip's `$BF` status port.

## How it could be settled

Inspect pinned `segae.cpp` IRQ callbacks and trace pin `/INT` on both 315-5124 packages on a System E PCB.

## Current implementation choice

No driver yet. Verify in Stage 0 before implementing `crates/top-arcade-systeme`.
