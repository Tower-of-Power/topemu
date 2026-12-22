---
system: lynx
component: "ComLynx electrical loading"
question: "How do TXOPEN, cable insertion and powered-off peers affect the line and NOEXP?"
impact: medium
impact_note: "power transitions, connection changes and multi-seat loading"
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2264 — ComLynx loading, TTL mode and connector detection

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

What do the ring and NOEXP do on actual boards at insertion/removal, with TXOPEN clear, or with a powered-off unit attached? How do loading and cable length affect edge timing?

## Why it matters

The link may stop or become asymmetric in mixed power states and during connection changes.

## What the references say

Epyx Handy §§11.1, 12.8 and 13 specifies TTL-high reset, open collector with pull-up when enabled, plug detection and the powered-off bus caveat. Atari's Lynx Hint Book p. Lynx .7 gives a driver-loading specification for up to 18 consoles. Gearlynx uses ideal drive levels, asserts peer output when TXOPEN is set and reads NOEXP high with no cable (`src/mikey_inline.h:124–128,352–379,1761–1786,1902–1914`, pin 29d44b8).

## How it could be settled

Measure ring voltage, rise time and IODAT.2 for representative I and II boards with a straight-through cable, port disconnected/attached, differing seat counts and peer power states. Record the board and cable revision for each trace.

## Current implementation choice

Follow Gearlynx's ideal open-collector bus for TXOPEN participants, with cable presence supplying NOEXP independently. Product limit is 2–8 local seats under D12. Electrical loading and a powered-off clamp have no calibrated baseline.
