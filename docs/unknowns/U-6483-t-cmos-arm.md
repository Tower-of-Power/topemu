---
system: arcade
component: "T-Unit CMOS"
question: "Does an unarmed T-Unit CMOS write reach SRAM?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6483 — T-Unit CMOS

## Question

Does an unarmed T-Unit CMOS write reach SRAM?

## Why it matters

A stray store may change battery-backed settings.

## What the references say

Midway MK hardware study, lines 250–253,337–338 (single-source). Wolf requires an arm. The corresponding T lockout is unconfirmed.

## How it could be settled

Issue two writes per enable and observe write strobes and retained values.

## Current implementation choice

Consume one arm per mapped T or Wolf CMOS store.
