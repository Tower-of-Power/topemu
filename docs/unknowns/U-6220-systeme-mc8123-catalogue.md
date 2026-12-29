---
system: arcade
component: "System E MC-8123 catalogue"
question: "Which System E sets and clones use MC-8123 vs plain Z80, and what are their exact 317-xxxx key IDs and verified hashes?"
impact: high
impact_note: "blocks accurate ROM set declarations in top-arcade"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6220 — Per-set MC-8123 deployment and 317-xxxx catalogue

## Question

For the nine primary System E titles (*Fantasy Zone II*, *Opa Opa*, *Tetris*, *Astro Flash*, *Riddle of Pythagoras*, *Hang-On Jr.*, *Transformer*, *Slap Shooter*, *Megumi Rescue*) and their clones/revisions, which exact sets fit an **MC-8123** encrypted CPU module vs a **plain Z80**, and what are the exact `317-xxxx` / `834-xxxx` IDs, parent/clone relationships, ROM lengths, CRC32, and SHA-1 digests?

## Why it matters

Secondary summaries disagree on *Tetris* (`tetrisse`) and on *Astro Flash* (`astrofl`, JP) vs *Transformer* (`transfrm`, export). `crates/top-arcade/src/romset/systeme.rs` must declare verified media facts with exact pinned provenance under ADR-0075 §3 and `CLEAN-ROOM.md`.

## What the references say

- **M** (secondary listings): consistently identifies *Opa Opa* (`opaopa`, `317-0042`) and *Fantasy Zone II* (`fantzn2`, `317-0057`) as MC-8123 (`single-source`).
- **A** (Arcade-History): cites `834-5803` for *Riddle of Pythagoras* (`single-source`).
- This study brief lists `fantzn2`, `opaopa`, `tetrisse`, `astrofl`, and `ridleofp` as MC-8123 and `hangonjr`, `transfrm`, `slapshtr`, and `megumi` as plain Z80; secondary search snippets were inconsistent for `tetrisse`, `astrofl`/`transfrm`, and `ridleofp` (`unknown` pending pinned `segae.cpp` audit).

## How it could be settled

Inspect a pinned revision of `mamedev/mame` `src/mame/sega/segae.cpp` `ROM_START` / machine-config blocks and cross-check against System E PCB photos. Record only media facts (names, sizes, CRC32, SHA-1, parent/clone) — never key bytes.

## Current implementation choice

No driver or `romset/systeme.rs` yet. Resolve in Stage 0 before populating declarations.
