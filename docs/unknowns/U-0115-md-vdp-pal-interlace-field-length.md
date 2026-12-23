---
system: md
component: "MD VDP vertical timing"
question: "How many internal-V steps does each PAL interlace field contain?"
impact: medium
impact_note: "313+313 versus 312+313"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0115 — PAL interlace field length

- System: `md`
- Component: MD VDP vertical timing
- Impact: **medium** — a PAL interlace frame is either 313+313 or 312+313
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In PAL interlace mode 1 and mode 2, how many internal-V steps does each field contain? Exodus models 312 when the odd flag is clear and 313 when it is set, and the author left a TODO on the subtraction. BlastEm and ares use 313 for both fields.

## Why it matters

A 625-line television frame is 312+313, so both fields cannot be 313 if the frame is a standard PAL frame. That arithmetic is not a measurement of this VDP. The wrong count shifts every PAL interlace raster effect by a line on one field. NTSC interlace 262/263 is specified and is not this question. Whether PAL and NTSC share slot sequences is [U-0015](U-0015-md-pal-ntsc-timing-equivalence.md).

## What the references say

- **crates/top-vdp/src/lib.rs, PAL interlace** — Exodus stores `linesPerFrame` as 313 even for the interlace rows, and the 312 comes from subtracting one from the active-scan maximum. The TODO is the author's. The subtraction is applied for PAL interlace and not for NTSC. BlastEm and ares stay on 313 for both fields. Confidence: `single-source` for the Exodus 312/313 model, `single-source` for "always 313" (two cores, so this is `consensus` of those two against Exodus, and the spec refuses to promote it). The silicon count is `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md, V-08** — Exodus `S315-5313_Timing.cpp` interlace-enabled settings: even field totals 312 and odd totals 313 when steps are counted as the review describes, summing to 625. Exodus flags the construction with a TODO. The spec's earlier "still 313 lines" for both fields used the non-interlace jump. The review did not confirm the construction on hardware.
- **crates/top-vdp/src/lib.rs, claim 12** — Non-interlace NTSC V28 is 262, PAL V28 and PAL V30 are 313, NTSC interlace is 262/263. Those are `hw-measured`. PAL interlace is the open cell of that claim.

## How it could be settled

Self-measuring ROM on a PAL console. Count internal-V steps on each field, interlace mode 1 and mode 2, into save RAM. 312/313 is not the pass condition by itself: the count is the result. NTSC is the control, where 262/263 should already match.

## Current implementation choice

The current choice is implemented in `crates/top-vdp/src/field.rs` (`field_rows`). The Mega Drive selects it in `crates/top-md/src/board.rs` (`vdp_config`).

Spec interim (`crates/top-vdp/src/lib.rs`, PAL interlace): do not treat 312/313 as `hw-measured` or as `consensus`. Do not treat "always 313" as measured either. Neither field length is a pass condition until the ROM counts it.
