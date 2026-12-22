---
system: mld
component: "Video and digital addresses"
question: "Where do chapters, digital tracks, CLV time and picture numbering diverge at boundaries?"
impact: high
impact_note: seeks can select the wrong chapter or picture
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0865 — Mega LD Video and digital addresses

- System — `mld`
- Impact — high
- Source keys and contract — [ld-drive](../../crates/top-core/src/mld/transport.rs) and P0

## Question

Where do chapters, digital tracks, CLV time and picture numbering diverge at
boundaries?

## Why it matters

A one-picture error can select a different branch. Invalid numbers may leave a
previous target armed.

## What the references say

R:1701–1850,2257–2319,2387–2523 and D:604–614 (single-source, ares) use the
digital TOC and rounded ABA mapping. Notes suggest chapter precedence. Track 00
can pass validation yet fail the final relative seek. The hardware result is
`unknown`.

## How it could be settled

Use CAV and CLV with deliberately unequal chapter and index markers. Compare
O11–19, stop readback and the displayed marker after track 00, explicit first
track, nominal second boundaries, lead-in, lead-out and invalid BCD. Repeat
without digital sound where possible.

## Current implementation choice

Use the format-specific seek and stop tables with explicit track 01 for positive
tests. Missing regions have no picture. Do not derive a chapter map from the
TOC. R1 is a spec only. No hack added.
