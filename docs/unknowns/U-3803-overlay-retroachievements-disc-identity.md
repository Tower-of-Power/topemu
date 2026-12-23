---
system: mcd, ngcd, pce, pcfx, 3do
component: "Disc overlays and RetroAchievements identification"
question: "Which RetroAchievements disc identifications see the sectors an overlay changes, and what does RetroAchievements expect from an emulator when they do not?"
impact: medium
impact_note: "decides whether an overlaid disc may claim Hardcore under the base game's set"
filed_from: "[ADR-0043](../adr/0043-graphics-packs-and-content-overlays.md) §6.2"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3803 — RetroAchievements identity of an overlaid disc

## Question

ADR-0005 §10.5 says achievements "follow the content identity
RetroAchievements computes for the resolved image" and that a virtual entry
"never inherits its base game's set". For a cartridge this is simple: the
identification covers the whole image, so any patch changes it. For disc
systems the identification may cover only part of the disc. An overlay that
replaces a text file then leaves that identification equal to the base
game's, while TopEmu's own identity (`disc-canon-v1`) differs.

1. For each disc system the project supports, which part of the disc does the
   RetroAchievements identification read?
2. When an overlay does not change that part, does RetroAchievements want the
   emulator to treat the session as the base game (as it necessarily does for
   a pre-patched image file with the same bytes), to refuse Hardcore, or to
   report something?

## Why it matters

ADR-0043 §6.2 admits an overlay in an integrity epoch under the identity of
its result, and computes the RetroAchievements identification from the
resolved image without copying the base's answer by lineage. That is
consistent with ADR-0005 and with how a pre-patched image behaves on any
emulator. It also means a gameplay-changing overlay that avoids the
identified sectors would earn the base game's achievements in Hardcore. For a
translation that is what players expect. For a difficulty mod it is not.

## What the references say

- `docs/retroachievements-approval.md` records the project's approval process
  and does not cover soft-overlaid discs.
- The identification methods are implemented in the rcheevos library that
  `crates/top-rcheevos` wraps. They were not read for ADR-0043. Confidence:
  `unknown` here; the answer to point 1 is a matter of reading public
  documentation.
- Point 2 is policy of a third party and has no documented answer known to
  this project. Confidence: `unknown`.

## How it could be settled

1. Read the public description of each disc identification method and record
   it per system in the achievements documentation.
2. Ask RetroAchievements as part of the approval conversation the project
   already has to hold. This is outward-facing and is the owner's step.

## Current implementation choice

None: no overlay code exists. ADR-0043 §6.2 records the rule above. Until
point 2 is answered, step O5 of ADR-0043 should list an active overlay chain
in the integrity report whenever achievements are on, so that the fact is
visible and a stricter policy can be applied without a format change.
