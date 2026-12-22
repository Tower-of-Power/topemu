---
system: a7800
component: "Catalogue evidence gaps and raw BIN collisions"
question: "Which catalogue rows can move from header claims or single-source records to board evidence, and how often can a plausible 7800 footer and geometry occur in MD and 2600 binaries?"
impact: low
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1835 — Catalogue evidence gaps and raw BIN collisions

- System: `a7800`
- Component: cartridge
- Impact: **low**

## Question

Which catalogue rows can move from header claims or single-source records to board evidence, and how often can a plausible 7800 footer and geometry occur in MD and 2600 binaries?

## Why it matters

A false positive starts the wrong machine. Missing board facts leave a user choice for ambiguous raw media.

## What the references say

The facts table has a row for every non-BIOS payload of the No-Intro main, Aftermarket and Private sets as read on 2026-12-22. Most Aftermarket rows rest on A78 header claims, and most retail rows on period notes and emulator records rather than traced boards. The two Donkey Kong XM demos declare POKEY at `$4000` over EXROM, which the board model cannot express. Ten Aftermarket rows labelled PAL carry no region because the label and an NTSC header disagree. A78 documents explicit metadata, and the period 7800 guide documents the vectors in mapped cartridge space. Neither provides proof of a raw candidate's family based on vectors alone. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Record versioned DAT revisions for the sampled sets. Trace boards for the single-source rows, find wiring evidence for the Donkey Kong XM overlap, and quantify weak-footer collisions on locally owned MD/2600 corpora using the family probes, keeping payload bytes out of results.

## Current implementation choice

Use verified hashes or strong family markers first. Surface ambiguous files. Leave the board of an inexpressible overlap unresolved.
