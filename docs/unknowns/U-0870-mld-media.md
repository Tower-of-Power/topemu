---
system: mld
component: "MMI qualification"
question: "Which capture and tool versions reproduce region counts, field order, EFM boundaries and VBI codes?"
impact: high
impact_note: misaligned streams can break boot or stop detection
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0870 — Mega LD MMI qualification

- System — `mld`
- Impact — high
- Source keys and contract — [media-mmi](../../crates/top-content/src/mmi/mod.rs) and P0

## Question

Which capture and tool versions reproduce region counts, field order, EFM
boundaries and VBI codes?

## Why it matters

A structurally valid archive can yield shifted audio, lost stops or an
unbootable data track.

## What the references say

M:9–105, R:36–144,2950–3016 and C:110–180 (single-source, ares) describe the
reader. P0 §5 cites Nemesis and ld-decode separately (single-source each). No
verified public end-to-end equivalence or retail sample was available. Retail
equivalence is `unknown`.

## How it could be settled

Compare two independent decodes of an authorized capture with an indexed MMI.
Pin tool versions and compare region counts, per-field hashes, primary and
fallback code tables, first and last audio markers, track boundaries and
effective sector/subcode digests. Keep only hashes and observations here.

## Current implementation choice

Qualify the pinned reader subset with independently authored sides. Reject
unsupported layouts explicitly. Keep RF conversion and retail compatibility
unclaimed. R1 is a spec only. No hack added.
