---
system: neogeo
component: "Sample ROM reads past the end"
question: "What do the ADPCM-A and ADPCM-B buses read past the end of V-A or V-B on a real cartridge: zero, a mirror, or bus noise?"
impact: medium
impact_note: "`$00` past the region length, no mirror"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2420 — Sample ROM reads past the end

- System — `neogeo`
- Impact — medium
- Source keys and contract — pcm_buses.rs quirk 4; S-NG-CART #840, M-NG epic

## Question

What do the ADPCM-A and ADPCM-B buses read past the end of V-A or V-B on a real cartridge: zero, a mirror, or bus noise?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

Geolith returns `$00` past the stored length (and reads one byte past it at the length itself, a defect). MAME maps the ROM at its length and leaves the rest of the 24-bit space unmapped, with a default value not checked here. No reference mirrors the ROM. Unconnected address lines on a real board would mirror.

## How it could be settled

A sample whose end address crosses the end of a short V ROM, played on hardware and recorded.

## Current implementation choice

`$00` past the region length, no mirror. `single-source (Geolith)`.
