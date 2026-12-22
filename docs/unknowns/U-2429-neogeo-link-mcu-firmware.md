---
system: neogeo
component: "Link MCU firmware identity and availability"
question: "Is the HD6301V1 firmware the same on all three linkable cartridges, which image shipped on final boards, and can a user obtain it for a model of the part?"
impact: low
impact_note: "a level-2 link model"
filed_from: "link-cable section of the [Neo Geo MVS specification](../../crates/top-neogeo/src/mvs.rs) (issue #974) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2429 — Link MCU firmware identity and availability

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirk 27, issue #974, M-NG plan

## Question

Is the Hitachi HD6301V1 firmware the same on all three linkable cartridges, which image (internal or external ROM) shipped on final boards, and can any of it be obtained by a user for a model of the part?

## Why it matters

A level-2 link needs either the real firmware in a model of the HD6301V1 or a protocol re-derived without it. If the images differ per game, one model with one image is not enough.

## What the references say

- MAME carries an 8 KiB image for Riding Hero (and its second set), commented as dumped from a prototype with an external ROM and not confirmed to match a final board or the other two games, and lists 4 KiB images for League Bowling and Thrash Rally as not dumped (`mame@7713cf71:src/mame/snk/neogeo.cpp:3288-3295,3317-3324,3818-3823,4481-4488`).
- MAME's multi-play note says the part has a 4 KiB internal ROM that has not been dumped (`mame@7713cf71:src/mame/snk/neogeo.cpp:2940-2941`). The sizes in the note and in the Riding Hero region differ.
- No reference runs the image.

## How it could be settled

A dump of a final cartridge's part (owner or community), compared by SHA-1 with the prototype image; or a statement from a person who has one.

## Current implementation choice

None. The core would load an MCU image only from the user's own files at run time and never ship one.
