---
system: arcade
component: "Killer Instinct Pricing and audit retention"
question: "Where are custom prices, high scores, volume and audits retained across power loss on each board?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6313 — Pricing and audit retention

## Question

Where are custom prices, high scores, volume and audits retained across power loss on
each board?

## Why it matters

Attaching the wrong durable device would lose bookkeeping or duplicate state across
cabinets.

## What the references say

A pp. 14,28 and B pp. 19,29,33 (official) call the setting disk or CMOS. K
38–141,523–562,777,806,831 (single-source) provides writable disk declarations and no
identified battery or RTC interface.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Change one adjustment at a time, correlate writes with ATA sector indices and
cold-start readback. With authorized test media compare fresh and retained overlays.
Inspect any residual retention for an independent powered device or timebase.

## Current implementation choice

No driver yet. Preserve disk writes in an isolated overlay. No extra battery, EEPROM
or RTC is declared pending evidence.
