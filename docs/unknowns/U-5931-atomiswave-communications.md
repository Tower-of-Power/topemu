---
system: arcade
component: "Atomiswave serial, link and AW-NET selection"
question: "Which host interfaces and protocols serve the modem, local link and SAMLAN module?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5931 — Serial, link and AW-NET selection

## Question

Which host interfaces and protocols serve the modem, local link and SAMLAN
module?

## Why it matters

Local multiplayer and persistent network settings require the correct endpoint
and timing.

## What the references say

S pp. 6–7,20–23 (official) separates serial connectors and menus. M 370–395
identifies Ethernet hardware. W reports modem support.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Inventory the module, capture enumeration, line rates, handshake and interrupts
on two isolated test cabinets. Compare absent, unconnected and connected states
with EEPROM changes by hash.

## Current implementation choice

No driver yet. Expose disconnected endpoints by default. Keep serial and Ethernet transcripts
on emulated time.
