---
system: md
component: "MD VDP sprites / status"
question: "Does the sprite pixel cap set SOVR, or only the count cap?"
impact: low
impact_note: the count cap is adopted
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0117 — Does the sprite pixel cap set SOVR?

- System: `md`
- Component: MD VDP sprites / status
- Impact: **low** — the count cap already sets the flag; this is the dot cap only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Status bit SOVR is set when the per-line sprite count reaches 16 (H32) or 20 (H40). Does the pixel cap (256 or 320 pixels) also set it?

## Why it matters

The manual's 17/21 wording matches the count cap (one past 16/20). Software that polls SOVR to detect a dot overflow, and a test that asserts the bit for a pixel-cap drop, are testing a rule the sources do not establish. H32 masking is [U-0110](U-0110-md-vdp-h32-sprite-mask.md).

## What the references say

- **crates/top-vdp/src/lib.rs, status and sprite caps** — Genesis Plus GX sets the bit when the Y/size scan's count reaches the per-line maximum and then stops the scan. The walk bound (64 or 80) is a separate limit and is not this flag. Exodus separates a sprite-overflow flag from a dot-overflow flag and leaves a TODO asking whether the status bit is the count, the dots, or both. ares has the flag, clears it on status read and on power, and no site in the tree sets it; that is an ares gap, not evidence against the count cap. Confidence: count-cap SOVR is `consensus`, and the manual's 17/21 wording agrees. Pixel-cap SOVR is `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md, V-10** — The same Exodus TODO, and upstream ares never sets `sprite.overflow`. "Downgrade pixel-cap SOVR to `unknown` with the ROM as oracle; keep count-cap." The spec did that.

## How it could be settled

Nemesis's Sprite Masking and Overflow Test ROM on hardware. Record SOVR for a count-cap line and for a pixel-cap line that stays under the count cap. Do not set the bit on a pixel-cap drop until that ROM says so.

## Current implementation choice

`top-vdp` (prior discussion): the count cap sets SOVR; the pixel cap drops the tiles that do not fit and does not set it (`pixel_cap_truncates_without_setting_sovr`).

Spec interim (`crates/top-vdp/src/lib.rs`, status SOVR): the count cap sets SOVR. Do not set SOVR on a pixel-cap drop.
