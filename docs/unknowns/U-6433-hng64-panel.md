---
system: arcade
component: "Hyper Neo Geo 64 Fighting interface"
question: "How do Rev 1 and Rev 2 harnesses, auxiliary contacts and switches feed the MCU input banks?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6433 — Hyper Neo Geo 64 Fighting interface

## Question

How do Rev 1 and Rev 2 harnesses, auxiliary contacts and switches feed the MCU input banks?

## Why it matters

Player two and the fourth action can disappear under the wrong wiring.

## What the references say

W distinguishes edge and front connections. P 242–253, 381–387, 412–413 describes switch choices. M 1537–1591 spans player two across banks.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

With the service screen active, record each contact and both players together for each harness. Compare bank select, port data and report bits, including unused DIP positions.

## Current implementation choice

No driver yet. Keep four logical actions and physical panel choices separate. Treat the second-player shift as provisional.
