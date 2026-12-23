---
system: 32xcd
component: disc target hints
question: "Which 32X CD discs carry neither the SEGA 32X designation nor the ID fields of a known release?"
impact: low
impact_note: library classification, the player can choose the console
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12), narrowed by issue #2126"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0807 — 32X CD disc target hints

- System — `32xcd`
- Impact — low — library classification
- Contract and survey — [disc family resolver](../../crates/top-content/src/disc/family.rs), "32X CD discs within the Sega family"

## Question

Which 32X CD discs carry neither the `SEGA 32X` designation nor the ID fields
of a known release?

## Why it matters

A missed disc starts on a Mega CD without the 32X. A false positive starts a
Mega-CD disc on the wrong machine.

## What is settled

A survey of 60 images on 2026-12-23 covered the six retail 32X CD titles and
their Mega-CD releases. The designation is not reliable: 6 of the 20 32X CD
discs say `SEGA GENESIS`. No Mega-CD disc says `SEGA 32X`. The ID block alone
separates every 32X CD disc in the survey from its Mega-CD release.

## What is still unknown

- Pressings outside the survey: prototypes, regional variants without a
  public image and later revisions. Wikipedia's list of 32X games dates a
  Fahrenheit release in Brazil, which was not read.
- Homebrew. A disc built with a usual CD loader has no 32X mark in the boot
  area, so it cannot be told from a Mega-CD disc.

## How it could be settled

Read the ID block of each further pressing, compare it with the survey table
and add an entry only when a field separates it from the Mega-CD release.

## Current implementation choice

The designation first, then the table of known releases. Everything else is a
Mega-CD disc until the player sets "Disc system" in the game details. No hack.
