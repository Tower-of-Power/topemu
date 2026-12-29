---
system: arcade
component: "Midway Zeus — Zeus 1 scanout and sync"
question: "What active rectangle, INT0 pulse width and display-base latch edge does each programmed mode produce?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6355 — Zeus 1 scanout and sync

## Question

What active rectangle, INT0 pulse width and display-base latch edge does each
programmed mode produce?

## Why it matters

A crop or an interrupt on the wrong line affects MK4 backgrounds and Invasion
aim.

## What the references say

M p. 52 specifies low resolution at 16 kHz. B 259–287,1424–1426 starts at
400×256 and pulses on sync. V 699–725 derives a window from registers. Neither
confirms a 254-line active picture.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Time sync, blanking, INT0 and RGB edges with a marked border. Change CC at
varied horizontal positions and compare last old pixel with first new pixel.

## Current implementation choice

No Zeus driver yet. Derive counters from programmed totals and track blank and
sync independently. Keep the two-clock pulse provisional.
