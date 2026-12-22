---
system: a2600
component: cartridge
question: "Which console-space selector aliases and previous-cycle qualifiers apply to each physical 4A50 board revision?"
impact: medium
impact_note: "One misdecoded cross-window branch or read can replace program code or work RAM."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1444 — 4A50 hardware revisions and aliases

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which console-space selector aliases and previous-cycle qualifiers apply to each physical 4A50 board revision?

## Why it matters

One misdecoded cross-window branch or read can replace program code or work RAM.

## What the references say

Stella d3b63f6 provides a full port model with previous-data qualification and additional offset toggles (src/emucore/Cart4A50.cxx:86–185,258–324). John Payson describes the design at https://www.haerdin.se/files/vcs/4a50.html. Exact agreement on all mirrors and revisions has medium confidence.

## How it could be settled

Use a synthetic bank-label fixture followed by a representative 4A50 cartridge trace, exercising low/middle/high and the fixed page on consecutive accesses.

## Current implementation choice

Use Stella address/data masks and event order with bounded memory indices.
