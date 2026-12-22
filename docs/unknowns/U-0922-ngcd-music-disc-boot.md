---
system: ngcd
component: music disc boot
question: "What minimum authored disc contents boot the music player on stock firmware?"
impact: high
impact_note: gates standalone disc export
filed_from: "[M14 music editor](../adr/0018-music-editor.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0922 — Standalone Neo Geo CD music disc boot

- System — `ngcd`
- Impact — high — gates standalone disc export
- Source keys and contract — [ADR-0018](../adr/0018-music-editor.md) and M14

## Question

What is the minimum independently authored disc layout and boot content
that loads and starts an exported music player on stock Neo Geo CD
firmware?

## Why it matters

The music package can ship a Z80 player and 68k loader. A standalone
disc also needs a verified cold-boot path.

## What the references say

The Neo Geo CD system spec (`crates/top-core/src/ngcd/board.rs`)
documents the data-disc handoff through `IPL.TXT` and a successful
homebrew fixture on CDZ firmware (single-source for that observed
handoff). Minimum contents, checks and cross-firmware coverage remain
unknown. [U-0712](U-0712-ngcd-firmware-boot-traces.md) tracks the
broader firmware observations.

## How it could be settled

During M14-14 qualification, derive candidate layouts from public
documentation. Boot an independently authored synthetic fixture and
vary the volume, manifest and loader inputs on hash-identified firmware.
Record cold-boot results for named hardware before claiming standalone
disc support.

## Current implementation choice

M14-14 delivers the loader/player package. Standalone disc export
remains pending boot qualification.
