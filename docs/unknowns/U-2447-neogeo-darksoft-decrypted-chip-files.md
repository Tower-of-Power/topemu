---
system: neogeo
component: "Darksoft decrypted chip files"
question: "For a title whose cartridge chips are encrypted, are the chip files of a Darksoft pack byte for byte the normalized regions of this project, and how are chips of one role that the pack merges or splits named and ordered?"
impact: low
impact_note: "packs of encrypted titles only; they import as `.neo` meanwhile"
filed_from: "Darksoft and MiSTer content-format evaluation ([catalogue.rs](../../crates/top-content/src/neogeo/catalogue.rs), issue #970) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2447 — Darksoft decrypted chip files

- System — `neogeo`
- Impact — low
- Source keys and contract — catalogue.rs "Darksoft and MiSTer layouts"; S-NG-CART #840, F-NG-DARKSOFT #970, M-NG epic

## Question

For a title whose cartridge chips are encrypted, are the chip files of a Darksoft pack byte for byte the normalized regions of this project (after the P word swap, the C pair interleave and the S, M1 and V placement of the layout spec), and how are chips of one role that the pack merges or splits named and ordered?

## Why it matters

Accepting such a pack needs only the pinned hash of the normalized regions. If the layout differs from the assumption, an importer written from the assumption would pass its own tests and accept nothing a user holds, or worse, accept a wrong S that a recipe did not pin.

## What the references say

The `MiSTer` core's README says its core runs no decryption and calls the Darksoft pack the decrypted route. Its loader configuration lists explicit chip files only for titles outside the pack, and names them as MAME does. Nothing public that was read gives the byte layout of the pack's own files, nor the names of the files of a title in the pack. Confidence `single-source`.

## How it could be settled

On a developer's machine, with a pack the developer owns: hash each chip file and each recomputed normalized region against a reviewed recipe's pins (I-NG-QUAL), for one title per decryption family. Record only hashes and sizes, never bytes or paths. Until then the importer refuses such a pack with the typed member error and the user imports the title as a `.neo`.

## Current implementation choice

No Darksoft-specific import path. A pack of undecrypted titles imports through the generic hash path. A pack of decrypted titles is refused with a hash mismatch that names the member.
