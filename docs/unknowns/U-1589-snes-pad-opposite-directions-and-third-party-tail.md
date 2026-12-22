---
system: snes
component: "Standard pad"
question: "What opposite-direction contact policy should apply at the input boundary, and should any profile expose third-party pads returning `0` on bit 16+?"
impact: low
impact_note: "games sensitive to simultaneous U+D/L+R and pad-presence checks."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1589 — Standard pad opposite-direction contacts and third-party bit-16+ tail polarity

- System — `snes`
- Impact — low
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651

## Question

How should the host input boundary handle simultaneous opposite D-pad inputs (`Up+Down`, `Left+Right`) by default when a stock `SHVC-005`/`SNS-005` pivot rocker physically prevents them, and should any profile expose third-party pads whose bit-16+ serial tail reads `0` instead of `1`?

## Why it matters

Several retail titles glitch or crash on simultaneous `Left+Right` or `Up+Down` (making default suppression important for normal play), while TAS/synthetic fixtures may intentionally inject raw combinations. Some software checks bit 16+ for `1` to verify a connected authentic pad.

## What the references say

- Authentic `SHVC-005`/`SNS-005` pads tie the shift-register serial input to `GND` so reads `16+` return `1`, while some third-party clones leave serial-in high and return `0` (`hw-measured` / `consensus` across Mesen2 `Core/SNES/Input/SnesController.cpp:99-100`, ares `ares/sfc/controller/gamepad/gamepad.cpp:46-47`, Fullsnes, and SNESdev).
- On simultaneous opposite D-pad presses, Mesen2 (`SnesController.cpp:43-54`, pin `20ba206`) clears both opposing bits by default unless opposing-direction input is explicitly enabled (`single-source (Mesen2)`), whereas ares (`gamepad.cpp:69-79`, pin `f14ca40`) resolves opposites via last-held direction swap (`single-source (ares)`).

## How it could be settled

Verify authentic `SHVC-005` / `SNS-005` behaviour with synthetic switch closure on the PCB (confirming the shift register itself faithfully transmits simultaneous bits if closed), and confirm product input-policy defaults in the desktop/input design.

## Current implementation choice

Model authentic `SHVC-005`/`SNS-005` silicon (bit `16+` returns `1`), suppress simultaneous opposite D-pad directions by default using Mesen2's clear-both policy at the input boundary, and allow raw bit injection in synthetic test fixtures.
