---
system: 32xcd
component: firmware acceptance
question: "Which regional BIOS, board and media combinations reach each boot milestone in both modes?"
impact: high
impact_note: launch diagnostics
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0803 — 32X CD firmware acceptance

- System — `32xcd`
- Impact — high — launch diagnostics
- Source keys and contract — [composition §5](../../crates/top-core/src/x32cd/mod.rs (note 9))

## Question

Which regional BIOS, board and media combinations reach each boot milestone in both modes?

## Why it matters

A matched firmware slot can still fail in firmware, and a Mode 1 companion may only provide data or audio.

## What the references say

A/ `desktop-ui/emulator/mega-cd-32x.cpp:48–91` and
`desktop-ui/emulator/mega-32x.cpp:46–99` select firmware using different
primary media. G `loadrom.c:400–441,719–784` resolves regional CD
firmware. M `mdconsole.cpp:890–965,998–1001` lists regional sets and
non-working drivers. D `sega-32x.md:628–649` reports a homebrew success.
Each is `single-source`. A controlled hardware matrix is `unknown`.

## How it could be settled

Cross region and board revisions with hash-identified firmware, a local
disc, an alternate-region disc and a Mode 1 fixture. Separate tray
recognition, IP, SP, SH readiness, entry and transfer checksum. Record
host preflight refusals separately from actual firmware observations.

## Current implementation choice

Reuse regional catalog and mismatch diagnostics. Leave disc acceptance unverified until measured. This is an M6 specification decision. No new hack.
