---
system: md
component: "MD VDP VSRAM"
question: "What VSRAM value does column −1 use on early boards, and in H32?"
impact: medium
impact_note: early boards do not share one value
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0113 — Column −1 VSRAM on early boards, and in H32

- System: `md`
- Component: MD VDP VSRAM
- Impact: **medium** — the partial column is visible; early boards do not share one value
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In H40, what vertical-scroll value does the partial column (column −1) use on early boards: a stable AND of the two latched words, always zero, or an unstable AND? In H32, is that column 0, as both ares and BlastEm currently produce, or something else? Late boards are not the question.

## Why it matters

ares always ANDs VSRAM words 38 and 39 and cites Wing of Wor / Gynoug. That unconditional AND is the wrong default for a late board, which the spec already assigns to column 0's pair. Early 315-5313 / YM7101 parts, and H32 on every part, are still open. VSRAM *population* (how many words exist) is [U-0012](U-0012-md-board-revision-fingerprint-behaviours.md). Debug-register behaviour per die is [U-0003](U-0003-md-vdp-debug-register-per-revision.md). This entry is the partial-column value.

## What the references say

- **crates/top-vdp/src/lib.rs, column −1** — BlastEm splits by board. On MD2 VA4 and later (its VSRAM population larger than the minimum) the partial column uses VSRAM pair 0, the same value as column 0. On earlier boards the comment says the value varies by console: a stable AND of the two latched words, always zero, or an unstable AND, and the code implements the AND for now. ares always ANDs words 38 and 39. Confidence: late-board column 0 is the spec's adopted rule (`single-source`, BlastEm's board split). The early-board three-way split is `unknown` and per die. H32 is 0 in both ares and BlastEm, and BlastEm flags that as unconfirmed (`unknown`).
- **docs/research/reviews/spec-vdp-review-muse.md** — The review's disposition, as applied by the spec, did not adopt ares's unconditional AND. "ares's unconditional column-−1 AND (late boards use column 0)."

## How it could be settled

A self-measuring ROM, per board, H40 and H32: program two different VSRAM pairs, scroll so the partial column is on screen, and store which value was used (a capture, or a sprite collision the ROM can turn into a save-RAM byte). Early 315-5313, a Hitachi-made YM7101 if one is available, and one late board as the control that should match column 0.

## Current implementation choice

`top-vdp` (prior discussion): the late-board rule. In H40 the partial column uses column 0's pair; in H32 it uses 0. Pinned by `tests/render_spec.rs` (random per-column fields).

Spec interim (`crates/top-vdp/src/lib.rs`, column −1): late boards use column 0's VSRAM pair. Early-board AND / zero / unstable-AND is not chosen. H32 = 0 is unconfirmed and is not a pass condition.
