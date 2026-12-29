---
system: arcade
component: "Hyper Neo Geo 64 Korean boot region"
question: "Does the Korean boot image restrict cartridge acceptance independently of the I/O configuration?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6394 — Hyper Neo Geo 64 Korean boot region

## Question

Does the Korean boot image restrict cartridge acceptance independently of the I/O configuration?

## Why it matters

A region mismatch can be misdiagnosed as a cabinet fault.

## What the references say

W limits the Korean version to two Samurai games. P 62–71 qualifies this report. M 2731–2738 identifies four BIOS alternatives, without a measured compatibility matrix.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Hold PCB, control EEPROM and initialized save conditions constant. Compare service and boot results by firmware hash across the four fighters, then repeat with the matching driving and shooting kits.

## Current implementation choice

No driver yet. Select firmware explicitly and record guest errors without a host title filter.
