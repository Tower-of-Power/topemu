---
system: arcade
component: "CPS-3 Cartridge variants"
question: "Which original cartridge revisions populate FRAM and which persistent devices does each diagnostic expect?"
impact: medium
impact_note: "An absent device modelled as writable RAM can hide a diagnostic failure or create spurious saves."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5682 — CPS-3 Cartridge variants

## Question

Which original cartridge revisions populate FRAM and which persistent devices does each diagnostic expect?

## Why it matters

An absent device modelled as writable RAM can hide a diagnostic failure or create spurious saves.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 161–164, 172–175, 391–398, 419–427, 448–455, 2127] (single-source) separates the CPU battery and boot flash. The C/D summary and the type D population note differ in scope. Early tests address odd bytes.

## How it could be settled

Compare manufacturer parts lists and board photographs with intact cartridges of known revision. Record ordinary self-test results and whether settings and FRAM persist across normal power cycles. Leave security equipment intact.

## Current implementation choice

The recipe of each set (`crates/top-arcade/src/romset/cps3.rs`) states whether its cartridge has FRAM. The 3rd Strike and Bizarre Adventure sets have none, because [D 2127] reports access only from the early memory tests. Their reads give FF. Never treat missing retained state as blank game RAM.
