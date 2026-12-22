---
system: neogeo
component: "Cartridge ADPCM bus routing"
question: "Which cartridge boards wire the two YM2610 ROM interfaces to separate ROM chips, which share chips through the PCM bus-latch chip, and can a shared board differ in the..."
impact: medium
impact_note: "Shared when no V-B exists, separate when it does"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2421 — Cartridge ADPCM bus routing

- System — `neogeo`
- Impact — medium
- Source keys and contract — pcm_buses.rs quirk 3; S-NG-CART #840, M-NG epic

## Question

Which cartridge boards wire the two YM2610 ROM interfaces to separate ROM chips, which share chips through the PCM bus-latch chip, and can a shared board differ in the upper address bits between A and B?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

The references encode only two outcomes (V-B present or absent). MAME's board notes name a bus-latch and multiplexer chip but do not say which boards carry it. Board photographs and netlists were not examined.

## How it could be settled

Board-level evidence per PROG board, for example from schematic or trace work by the community, cited into the recipe `board` field.

## Current implementation choice

Shared when no V-B exists, separate when it does.
