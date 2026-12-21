# U-1835 — Catalogue gaps and raw BIN collisions

- System: `a7800`
- Component: cartridge
- Impact: **low**

## Question

Which unreviewed No-Intro payloads can be matched to evidenced boards, and how often can a plausible 7800 footer and geometry occur in MD and 2600 binaries?

## Why it matters

A false positive starts the wrong machine. Missing board facts leave a user choice for ambiguous raw media.

## What the references say

The v1 facts table contains selected locally measured payloads from the main, Aftermarket and Private sets. A78 documents explicit metadata, and the period 7800 guide documents the vectors in mapped cartridge space. Neither provides proof of a raw candidate's family based on vectors alone. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Obtain versioned BIN DATs locally. Review board evidence independently and quantify weak-footer collisions on locally owned MD/2600 corpora using the family probes, keeping payload bytes out of results.

## Current implementation choice

Use verified hashes or strong family markers first. Surface ambiguous files and retain the catalogue gap as follow-up work.
