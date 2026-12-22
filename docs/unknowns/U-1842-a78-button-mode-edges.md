---
system: a7800
component: "ProLine button-mode edge cases"
question: "Does the two-button mode follow the PB2/PB4 pin level (returning to one-button when the pin becomes an input), do INPT0–3 follow the buttons in one-button mode, and does the VBLANK D7 dump ground a ProLine button line?"
impact: low
filed_from: "[Atari 7800 I/O specification](../../crates/top-core/src/a7800/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1842 — ProLine button-mode edge cases

- System — `a7800`
- Impact — low
- Source keys and contract — Atari 7800 I/O specification (`crates/top-core/src/a7800/io.rs`, issue #588), M-A78 epic #535

## Question

Does the two-button mode follow the PB2/PB4 pin level (returning to one-button when the pin becomes an input), do INPT0–3 follow the buttons in one-button mode, and does the VBLANK D7 dump ground a ProLine button line?

## Why it matters

Games or homebrew that toggle SWBCNT at run time, or that read the buttons without selecting a mode, would see different fire buttons.

## What the references say

A7800 changes the mode only on a port-B write made while the bit is an output, and keeps INPT0–3 live in both modes; current MAME also keeps them live. ProSystem and js7800 follow the pin level (ProSystem comments that the table was checked on hardware) and force INPT0–3 to 0 in one-button mode. No 7800 reference applies the dump to the buttons.

## How it could be settled

Test ROM on a real console: set two-button, return SWBCNT to input, poll INPT0/1/4 with a ProLine button held; repeat with VBLANK D7 set.

## Current implementation choice

Mode follows the pin level; INPT0–3 follow the buttons in both modes; the shared TIA dump applies.
