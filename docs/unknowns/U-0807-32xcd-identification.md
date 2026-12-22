---
system: 32xcd
component: disc target hints
question: "Which additional designations or hybrid discs make the hardware field ambiguous or incomplete?"
impact: medium
impact_note: library classification
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0807 — 32X CD disc target hints

- System — `32xcd`
- Impact — medium — library classification
- Source keys and contract — [composition §9](../../crates/top-core/src/x32cd/mod.rs (note 14))

## Question

Which additional designations or hybrid discs make the hardware field ambiguous or incomplete?

## Why it matters

False negatives hide enhanced software. A false positive can launch the wrong machine.

## What the references say

F pp. 18–21 (`official`) separates disc and hardware identification.
Observation O in §9 (`single-source`) has a 32X designation and no CD
peripheral marker. A/ `mia/medium/mega-cd.cpp:38–90`, G
`cd_hw/cdd.c:610–635` and P `media.c:218–256` recognize discs without
proving a target (each `single-source`). Coverage beyond O is `unknown`.

## How it could be settled

For separately authorized samples, compare field classifications by
hash against documented releases and observed enhanced or fallback boot.
Include ordinary discs, homebrew, alternate pressings and later discs
of a set. Record false positives and negatives without sector bytes.

## Current implementation choice

Use the §9 positive hint plus per-game override. Preserve Sega family independently of the hint. This is an M6 specification decision. No new hack.
