---
system: a5200
component: "NTSC palette"
question: "Which hue start, hue step, saturation and luminance levels does a factory-adjusted 5200 produce?"
impact: low
impact_note: "presentation only; video codes are unaffected"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1928 — Measured NTSC colour calibration of a 5200

- System — `a5200`
- Impact — low — presentation only; video codes are unaffected
- Source keys and contract — Altirra 4.40 `gtia.cpp:157`, `palettegenerator.cpp`; `crates/top-gtia/src/lib.rs` note 30

## Question

Which hue start, hue step, saturation and luminance levels does a factory-adjusted 5200 produce?

## Why it matters

It sets the default RGB palette shown to users.

## What the references say

Altirra's default NTSC values are its own calibration (single-source). The manual quotes a nominal hue step near 24° and a board trimmer. The luminance ladder is a fit to an 800XL, not to a 5200.

## How it could be settled

Capture composite or luma/chroma output of a 5200 showing all 256 codes, with the colour trimmer set by the service procedure.

## Current implementation choice

The recipe of note 30. The palette stays presentation data and can change without touching emulation.
