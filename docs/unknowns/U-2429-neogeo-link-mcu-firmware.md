---
system: neogeo
component: "Link MCU firmware identity and availability"
question: "What are the programs of the two production HD6301V1 parts, K78 (Riding Hero, League Bowling) and M58 (Thrash Rally), and does K78 behave like the known prototype program?"
impact: low
impact_note: "linked Thrash Rally; confidence in the Riding Hero and League Bowling link"
filed_from: "link-cable section of the [Neo Geo MVS specification](../../crates/top-neogeo/src/mvs.rs) (issue #974) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2429 — Link MCU firmware identity and availability

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirk 27, issue #974, M-NG plan

## Question

Is the Hitachi HD6301V1 firmware the same on all three linkable cartridges, which image (internal or external ROM) shipped on final boards, and can any of it be obtained by a user for a model of the part?

**Partial answer, 2026-12-30 (#1065).** The firmware is not the same on all three. Riding Hero and League Bowling carry a part marked K78 and Thrash Rally one marked M58 (`single-source`, a contributor's description of the boards). Neither is dumped. Open: whether K78 differs from the prototype program that is publicly documented, and everything about M58.

## Why it matters

A level-2 link needs either the real firmware in a model of the HD6301V1 or a protocol re-derived without it. If the images differ per game, one model with one image is not enough.

## What the references say

- MAME carries an 8 KiB image for Riding Hero (and its second set), commented as dumped from a prototype with an external ROM and not confirmed to match a final board or the other two games, and lists 4 KiB images for League Bowling and Thrash Rally as not dumped (`mame@7713cf71:src/mame/snk/neogeo.cpp:3288-3295,3317-3324,3818-3823,4481-4488`).
- MAME's multi-play note says the part has a 4 KiB internal ROM that has not been dumped (`mame@7713cf71:src/mame/snk/neogeo.cpp:2940-2941`). The sizes in the note and in the Riding Hero region differ.
- No reference pinned by this project runs the image.
- The description of MAME pull request 16497 (closed without a merge) names the parts K78 and M58, says which games carry them, and says that neither is dumped (`single-source`, not verified here). The two different command sets traced in #1064 agree with it.
- `neogeodev/COM-HD6301@716d3e79` publishes an annotated listing of the prototype Riding Hero program. Its commands agree with what Riding Hero and League Bowling send in the #1064 traces.

## How it could be settled

A dump of a final cartridge's part (owner or community), compared by SHA-1 with the prototype image; or a statement from a person who has one.

## Current implementation choice

No image is used. `top_neogeo::comm` models the behaviour of the prototype program for the two K78 games, on the assumption that K78 behaves the same (I-NG-LINK2, #1065). Thrash Rally keeps the no-partner stub, and a linked seat refuses it.
