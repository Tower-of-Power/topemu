---
system: arcade
component: "Hyper Neo Geo 64 VR4300 clock and reset"
question: "Which DivMode, PRId and oscillator values occur on production boards?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6390 — Hyper Neo Geo 64 VR4300 clock and reset

## Question

Which DivMode, PRId and oscillator values occur on production boards?

## Why it matters

The CPU budget, Count rate and Config readback affect every timeout.

## What the references say

P 106, 116 reports 33.333 MHz with both mode pins high. N pp. 55, 152, 164 (official) implies a triple-rate pipeline and half-rate Count. H 219 and M 2606 use a 50 MHz CPU.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Record CPU marking and mode pins, read PRId and Config at reset and count increments over a measured number of TClock periods on each revision.

## Current implementation choice

No driver yet. Use the reported strap as a provisional input. Keep the 50 MHz CPU case as a comparison experiment.
