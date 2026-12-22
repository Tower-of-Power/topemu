---
system: neogeo
component: "Sprite serializer"
question: "Which cartridges rely on the serializer on the mainboard and which carry their own (PRO-CT0, NEO-ZMC2 or NEO-CMC), and do the parts differ in any software-visible..."
impact: low
impact_note: any difference would show on cartridges that rely on the mainboard serializer
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2467 — Sprite serializer

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

Which cartridges rely on the serializer on the mainboard and which carry their own (PRO-CT0, NEO-ZMC2 or NEO-CMC), and do the parts differ in any software-visible corner such as the flip and even controls?

## Why it matters

A per-board and per-cartridge placement table decides which boards need which cartridge support, and an observable difference between the parts would need its own model.

## What the references say

The wiki lists NEO-ZMC2 on the MV1, MV1A, MV1F and MV2 families, PRO-CT0 on the MV4 and MV6, and integrated parts on MV1B and MV1C, and says AES cartridges carry the serializer (NEO-ZMC2, PRO-CT0, NEO-CMC pages, MVS_board_types oldid 9405). The MV4F row is cut off. MAME, Geolith and `FBNeo` model no separate serializer.

## How it could be settled

A board photograph survey or schematic for each board row, plus a cartridge that is run on an MVS with and without its own serializer.

## Current implementation choice

No serializer device: its effect is the pixel order of §9.3.
