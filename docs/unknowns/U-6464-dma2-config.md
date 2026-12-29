---
system: arcade
component: "DMA2 test and configuration"
question: "How do the high configuration byte, page and destination size affect writes?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6464 — DMA2 test and configuration

## Question

How do the high configuration byte, page and destination size affect writes?

## Why it matters

A different zero comparator or page calculation changes sprite transparency.

## What the references say

Midway MK hardware study, lines 265–288 (single-source). The test register and upper configuration fields lack verified effects.

## How it could be settled

Sweep input colors, test bits and page bits with a walking pixel destination.

## Current implementation choice

Retain all bits on readback. Decode the clip selector and compare source pixels with zero.
