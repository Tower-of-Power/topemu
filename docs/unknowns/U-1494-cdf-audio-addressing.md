---
system: a2600
component: "CDF family"
question: "How are waveform and sample addresses bounded and the sample nibble masked (Stella restricts and masks, Gopher2600 reads any mapped address without masking)?"
impact: low
impact_note: "out-of-range pointers and unmasked samples only."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1494 — CDF digital audio and waveform addressing

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

How are waveform and sample addresses bounded and the sample nibble masked (Stella restricts and masks, Gopher2600 reads any mapped address without masking)?

## Why it matters

A bad pointer reads zero in one emulator and flash or RAM in the other.

## What the references say

Stella d3b63f6 `CartCDF.cxx:280-325,640-690`; Gopher2600 ad4c8d5 `cdf.go:262-295`. Single-source each.

## How it could be settled

Probe a pointer outside data RAM on a board.

## Current implementation choice

Stella.
