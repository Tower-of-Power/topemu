---
system: arcade
component: "Hyper Neo Geo 64 Backup and flash decode"
question: "Which SRAM address lines, clock sideband bits and flash write enables reach the processors?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6393 — Hyper Neo Geo 64 Backup and flash decode

## Question

Which SRAM address lines, clock sideband bits and flash write enables reach the processors?

## Why it matters

Factory initialization, clock checks and power-cycle retention must remain independent.

## What the references say

P 111–122, 173, 407–422 identifies flash, RTC, SRAM and EEPROM. M 834–854, 1240–1250 and 3189–3194 models a 16 KiB save and an extra bit at RTC register D.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

On a lab board with test storage, trace chip selects, high SRAM address lines and write enables during service operations. Compare retained patterns after a power cycle and read the clock with and without the service attachment.

## Current implementation choice

No driver yet. Expose the observed SRAM window, seed the RTC deterministically and leave firmware read-only pending evidence.
