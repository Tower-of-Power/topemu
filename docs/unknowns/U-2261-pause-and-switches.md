---
system: lynx
component: "Pause and switch readback"
question: "What do held Pause at cold start and the inactive strobe bits read?"
impact: low
impact_note: "early input and full-byte polling"
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2261 — Pause at cold start and SWITCHES strobe bits

- System — `lynx`
- Impact — low
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

What does the first `$FCB1` read return with Pause physically held before power-on? What values do bits 2 and 1 return at idle and near a cartridge access?

## Why it matters

The cold-boot input probe and software that inspects the full byte can distinguish these cases.

## What the references say

Epyx gives bit 0 to Pause and bits 2 and 1 to the inactive CART1 and CART0 signals (Handy hardware appendix, `$FCB1`). Gearlynx clears its input state at reset and its normal input path contributes only Pause to the upper byte (`src/input.cpp:38–42`, `src/input_inline.h:88–137`, `src/types.h:87–99`, pin 29d44b8). Felix exposes inactive strobe levels (`libFelix/Suzy.cpp:183–188`, pin f5a9cda). Holani initially sets both bits high (`src/suzy/registers.rs:150–160`, pin 7871f5c).

## How it could be settled

Capture consecutive input reads while holding Pause across cold starts, polling across presses and releases, and interleaving `$FCB2/$FCB3` accesses. Probe Pause and both cart strobes alongside the CPU reads on both models.

## Current implementation choice

Use Gearlynx's cleared reset input until the session delivers its pad level. Reads leave the active-high Pause level intact and return zero in the other bits provisionally. A held real contact across cold reset remains unverified.
