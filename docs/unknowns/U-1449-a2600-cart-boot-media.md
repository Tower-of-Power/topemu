---
system: a2600
component: cartridge catalogue
question: "Which accessible, verifiable title SHA-1s cover each mapper absent from the three No-Intro sets?"
impact: medium
impact_note: "A per-scheme synthetic test alone may miss electrical differences or startup assumptions in shipped software."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1449 — Representative boot media for absent schemes

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which accessible, verifiable title SHA-1s cover each mapper absent from the three No-Intro sets?

## Why it matters

A per-scheme synthetic test alone may miss electrical differences or startup assumptions in shipped software.

## What the references say

The R-CART corpus and the pinned Stella properties and MAME software lists yielded the title hashes in the cartridge spec. The Atari Compendium and Stella entries name Toyshop Trouble and Homestar Runner as leads for 4A50 and EF, but the inspected sources did not establish matching SHA-1s. Several additional mapper IDs have no corpus match. Medium confidence in matching the names to board families.

## How it could be settled

Use authenticated developer releases or owner-provided dumps and record their hashes and mapper evidence. Compare startup banking and RAM behavior with synthetic vectors.

## Current implementation choice

Use synthetic fixtures for uncovered schemes and the cited SHA-1s for the available title milestones.
