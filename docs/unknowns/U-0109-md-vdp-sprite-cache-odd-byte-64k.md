---
system: md
component: "MD VDP sprite cache"
question: "What does an odd byte write in 64 KiB mode do to the sprite cache?"
impact: low
impact_note: "not the 128 KiB address-bit rule"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0109 — Sprite cache versus an odd byte write in 64 KiB mode

- System: `md`
- Component: MD VDP sprite cache
- Impact: **low** — Kabuto left it as a TODO; it is not the 128 KiB address-bit rule
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In 64 KiB VRAM mode, what does a byte write at an odd VRAM address do to the sprite-attribute cache? This is not the 128 KiB rule that a word write ignores address bit 0.

## Why it matters

The two rules read as if they contradict if they are collapsed into one sentence. A sprite table updated with byte writes, which some drivers do, will show a stale or a split cache entry on one of them. The 128 KiB fetch schedule itself is [U-0002](U-0002-md-vdp-slot-schedule-all-modes.md).

## What the references say

- **crates/top-vdp/src/lib.rs, new unknowns item 11** — "Kabuto left this as a TODO. It is not the 128 KiB rule that a word write ignores address bit 0." Confidence: `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md** — "`$05` (sprite table) correctly decodes A16 into the cache compare in 64 KiB mode, but the Sprite cache paragraph then says odd-address behaviour is open (Kabuto TODO) while the 128 KiB paragraph asserts bit 0 is ignored for CPU/DMA writes. Both can be true (address-pin vs cache-compare)." The review asked for the two to stay separate. It did not measure the odd byte.

## How it could be settled

A self-measuring ROM in 64 KiB mode: byte-write each byte of a sprite-table entry at an odd address, then force the sprite onto the next line and record whether the cached Y, size, link, and X match the byte that was written. Store the cache-visible fields by their effect on a one-sprite line (or by a debug-register read on a board where [U-0003](U-0003-md-vdp-debug-register-per-revision.md) says that read works). Do not apply the 128 KiB "ignore bit 0" rule as the expected result.

## Current implementation choice

The registered [HACK-0006](../hacks/HACK-0006-odd-sprite-cache-write.md) records the interim output and the measurement needed for removal.

Spec interim (`crates/top-vdp/src/lib.rs`, new unknowns item 11, and the review's separation): keep the 64 KiB odd-byte case open. Do not implement it by reusing the 128 KiB word-write rule.
