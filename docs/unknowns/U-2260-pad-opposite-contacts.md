---
system: lynx
component: "Pad contacts"
question: "Can a stock pad close opposite contacts and when does the register see a transition?"
impact: medium
impact_note: "synthetic opposites and sub-frame input polling"
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2260 — D-pad opposite contacts and transition timing

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Can the stock membrane or partially pressed rocker close both contacts of one axis on either board? How soon does a change or contact bounce appear in `JOYSTICK`?

## Why it matters

Synthetic hosts and replay can supply any combination. Games that poll for diagonals and edges can observe contention or debounce policy.

## What the references say

Gearlynx combines independent bits and returns the sampled byte (`src/types.h:87–99`, `src/input_inline.h:88–137`, pin 29d44b8). Felix has independent bit positions (`libFelix/IInputSource.hpp:8–44`, pin f5a9cda). Both are software observations. The Atari owner's manuals describe the stock directional pad without giving a simultaneous-opposite contact trace.

## How it could be settled

Log consecutive `$FCB0` reads while probing the individual switch signals on a stock I and II. Compare a diagonal, a rocking axis reversal, artificially closed opposite contacts and release.

## Current implementation choice

Follow Gearlynx's independent active-high direction bits. Synthetic input may produce `$C0` or `$30`. The core applies no winner selection or analogue debounce.
