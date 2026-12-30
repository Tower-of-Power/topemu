---
system: arcade
component: "Williams ADPCM overlay"
question: "Which device enables the 43 writable bytes over U3?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6471 — Williams ADPCM overlay

## Question

Which device enables the 43 writable bytes over U3?

## Why it matters

The sound program retains working data inside the ROM aperture.

## What the references say

Midway MK hardware study, lines 219–231 (single-source). The observed window covers FB9C through FBC6 inclusive.

## How it could be settled

Write patterns at both boundaries, change banks and pulse reset while observing select pins.

## Current implementation choice

Use a separate volatile RAM block at those addresses, preserved across a reset pulse.
