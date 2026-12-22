---
system: a2600
component: "TIA music profiles"
question: "Should the editor offer SECAM and PAL-60 profiles?"
impact: low
impact_note: editor profiles
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3133 — SECAM and PAL-60 music profiles for the TIA

- System — `a2600`
- Impact — low — editor profiles
- Source keys and contract — [ADR-0020](../adr/0020-atari-2600-family.md), [ADR-0018 D10](../adr/0018-music-editor.md)

## Question

Should the editor offer SECAM and PAL-60 profiles, and with which clocks?

## Why it matters

SECAM uses the 160,312,500 Hz epoch and PAL-60 the PAL clock with a 262-line
field. The two profiles shipped here are `a2600-ntsc-v1` (NTSC clock, 262
lines) and `a2600-pal-v1` (PAL clock, 312 lines). A composer who targets a
SECAM or PAL-60 console gets slightly different pitches and field rates.

## What the references say

ADR-0020 sets the clocks. Nothing yet says what a tracker should offer.

## How it could be settled

Ask which regions the owner wants for exports, then add the profiles, each
with a field length and a clock.

## Current implementation choice

Only NTSC and PAL. The export's `--region` flag chooses between them.
