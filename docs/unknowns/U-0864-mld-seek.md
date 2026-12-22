---
system: mld
component: "Seek dwell and search"
question: "What are the busy, first-sector, first-field and sound delays, and the true skip and scan rates?"
impact: high
impact_note: late pictures can miss branch deadlines
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0864 — Mega LD Seek dwell and search

- System — `mld`
- Impact — high
- Source keys and contract — [ld-drive](../../crates/top-core/src/mld/transport.rs) and P0

## Question

What are the busy, first-sector, first-field and sound delays, and the true skip
and scan rates?

## Why it matters

A branch deadline or HUD update can precede valid video even after a seek
appears complete.

## What the references say

R:2534–2552,2610–2668 and D:59–150,292–300,617–631 (single-source, ares) give
observed loop dwells, a CD-radius estimate, ineffective skip divisor −1 and a
search placeholder. Pioneer ARP2757 p. 91 (official) describes clear scan
without tying it to I03. The hardware result is `unknown`.

## How it could be settled

Time O06, CDC service, field markers and sound from cold load and repeated seeks
at inner, middle and outer radii. Include ±9, 100 and 1,000 pictures, paused
landings, I03=11, both search rates and reverse. Separate old-picture dwell from
time at the target.

## Current implementation choice

Use the pin’s enabled service countdown and movement table. Keep the search
fallback and one-shot discrepancy visible in tests. R1 is a spec only. No hack
added.
