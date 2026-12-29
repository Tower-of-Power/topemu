---
system: arcade
component: "TourVisión Game ID catalogue"
question: "What are the authentic Game IDs for armedf, pleag4, xevious, and the ~45 undumped titles?"
impact: low
impact_note: "complete software-list startup compatibility under stock V4 BIOS"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6261 — Unknown Game IDs and undumped titles

## Question

Which 8-bit Game IDs (0–209 in `V4-60`) belong to the dumped sets `armedf`, `pleag4`, and `xevious`, and which remaining entries in `V4-60`'s 210-slot table correspond to undumped or unverified TourVisión cartridges?

## Why it matters

Without the authentic Game ID pins from the physical V4 cartridge or adapter, the stock `V4-60` BIOS cannot run the game's intended player count, lockout rules, or automated startup sequence.

## What the references say

MAME `hash/pce_tourvision.xml:20–73` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) lists `armedf`, `pleag4`, and `xevious` with `id="0xff"` and notes ~45 undumped titles plus one rumored release (`single-source (MAME)`). System11 (`?p=1943`) documented 210 populated entries in `V4-60` (some IDs shared across games).

## How it could be settled

Measure `ID0–ID7` with a multimeter on surviving V4 cartridges or V1-to-V4 adapters for the three unknown sets and any newly surfaced titles.

## Current implementation choice

No driver yet. Plan keeps unknown-ID sets flagged as inventory-only / unverified under stock V4 BIOS rather than guessing IDs.
