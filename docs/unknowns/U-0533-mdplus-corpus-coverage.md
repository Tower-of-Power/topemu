---
system: md
component: "MD+ owner corpus coverage and per-hack requirements"
question: "Do the uninspected owner archives contain IPS patches, BIN audio, MP3 or OGG? Which exact hacks require file/DMA, enhanced SRAM/mapper/PCM features or FM fallback? Are the separately labelled soundpacks complete playable media?"
impact: medium
impact_note: patch workflows, audio format support and profile selection
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0533 — MD+ owner corpus coverage and per-hack requirements

- System: `md`
- Component: MD+ content import and real-hack acceptance
- Impact: **medium** — patch workflows, audio format support and profile selection

## Question

Do the uninspected owner archives contain IPS patches, BIN audio, MP3 or OGG?
Which exact hacks require file/DMA, enhanced SRAM/mapper/PCM features or FM
fallback? Are the separately labelled soundpacks complete playable media?

## Why it matters

An archive name cannot establish its contents. A two-archive sample cannot
justify claiming compatibility with the whole collection or absence of IPS.

## What the references say

[`crates/top-cart/src/megasd.rs` behaviour note 11](../../crates/top-cart/src/megasd.rs)
records the 2026-12-09 metadata survey: 130 ZIPs, 73 labelled soundpacks.
Two inspected hack-labelled ZIPs contain prepatched ROMs; one includes a CUE
and 16 WAV members. Neither contains IPS. All recorded identities use SHA-1.
Other contents and WAV encoding remain `unknown`. The inspected C/S/T music
paths do not demonstrate extended file/SRAM/PCM needs (`single-source` driver
observations; see the spec's pinned citations), not proof about every hack.

## How it could be settled

A separately authorized, bounded metadata census of remaining archives;
inspect author driver/docs per exact revision, validate CUE/audio headers and
run local acceptance on owner-supplied content. Fetch one archive at a time,
keep binaries out of git and API submissions, and delete downloads promptly.
The present task's two-download budget is exhausted.

## Current implementation choice

Keep capabilities and per-hack acceptance explicit; do not advertise
uninspected formats or universal fallback. No hack registered.

P1 host import supports uncompressed CDDA WAV and one monolithic BINARY member.
Per-track BIN/mixed BIN sets remain refused as unconfirmed; compressed formats
are refused. This synthetic-test implementation adds no corpus acceptance
claim. See [MD+ pack import policy](../../crates/top-content/src/disc/mdplus.rs).
