---
system: arcade
component: "Hyper Neo Geo 64 Board identification"
question: "How does the MCU read BR9020F configuration and publish a valid board report?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6431 — Hyper Neo Geo 64 Board identification

## Question

How does the MCU read BR9020F configuration and publish a valid board report?

## Why it matters

Cabinet identity and startup errors must follow the fitted interface.

## What the references say

P 232–240 reports a successful EEPROM substitution. M 1066–1081, 2552–2573, 2745–2752 lists all three images but substitutes an ID when reading shared RAM.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Correlate serial select, clock, data direction and MCU writes to shared offset 600 at boot with each original matching board. Check first read timing and byte order.

## Current implementation choice

No driver yet. Use one verified seed per kit and model serial pins. Leave identification unqualified until MCU execution produces the report.
