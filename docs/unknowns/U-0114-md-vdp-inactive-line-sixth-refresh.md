---
system: md
component: "MD VDP refresh / DMA bandwidth"
question: "Inactive-line DMA source count: 198/161 or Kabuto's 200? (The sixth refresh itself is confirmed on the die model, 2026-11-30.)"
impact: medium
impact_note: "two source words per line of inactive DMA"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0114 — Does an inactive line have a sixth refresh slot?

- System: `md`
- Component: MD VDP refresh / DMA bandwidth
- Impact: **medium** — two source words per line of inactive DMA, H40 and H32
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a line with the display off, and separately in deep vertical blank, does the VDP refresh the slot the four cores call slot 6, in addition to the active-line refreshes? Kabuto's fast DMA loses 10 slots a line, which is five pairs and no sixth refresh. The four cores' inactive map gives 198 H40 source words and 161 H32 source words.

## Why it matters

Fast DMA fills during vertical blank and with the display disabled. Two extra refresh slots change the 68000-clock formulas homebrew uses. The active line's five H40 refreshes (slots 38, 70, 102, 134, 166) and four H32 refreshes are not this question. Arbiter refresh stealing on the 68000 bus is [U-0005](U-0005-md-bus-arbiter-waits-refresh-dma.md).

## What the references say

- **crates/top-vdp/src/lib.rs, Divergences and new unknowns item 17** — The inactive line adds slot 6 in all four cores (ares, BlastEm, Genesis Plus GX, Exodus). Kabuto measured 10 slots lost on the fast path, five pairs and no sixth refresh. Confidence: `consensus` of the four cores for the sixth refresh. Not `hw-measured`. Kabuto's 10 is the dissent, `hw-measured` by one author, and the spec keeps it as that dissent.
- **docs/research/reviews/spec-vdp-review-muse.md, as applied** — "inactive lines, including deep vertical blank, use the third column and slot 6 is a refresh in all four cores" was adopted as the core agreement. "Kabuto's 10 lost fast-DMA slots (kept as the dissent against the sixth refresh, so that refresh is `consensus`, not `hw-measured`)."
- **crates/top-vdp/src/lib.rs, test expectations** — "200 H40 if the only difference is the sixth refresh." Display-off and deep vertical blank are separate counts.
- **Nuked-MD sim, 2026-11-30 (VDP-Q)** — VRAM-bus trace. A deep-vertical-blank line and a display-disabled active line both refresh at slot 6 (internal H `0x1F5`) as well as at the five active positions: six refreshes and 204 external slots in H40, and five refreshes and 166 external slots in H32. **The refresh count is settled on the die model** (`hw-measured` by die analysis). The trace cannot see the 68000-side DMA source block after a refresh, so the source-word count (198/161 versus Kabuto's 10 lost slots) is still open.

## How it could be settled

The same self-measuring DMA ROM as the clock formulas: display off, and deep vertical blank, H40 and H32, count source words per line into save RAM. 198/161 supports the four-core map. 200 H40, if the only difference is the sixth refresh, supports Kabuto. One MD1 (Kabuto's class) and one later board.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, inactive refresh): implement the sixth refresh. Inactive H40 source slots 198, H32 161. The test ROM can overturn it. A test that encodes the sixth refresh is `consensus`, not `hw-measured`.

Update 2026-11-30 (VDP-Q): narrowed to the DMA source-slot count. The sixth refresh itself is no longer in doubt for the die model.
