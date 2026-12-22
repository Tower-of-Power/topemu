---
system: sms
component: "YM2413 key scale"
question: "The block-7 slopes are measured. Are Table III-4's middle patterns a documentation error, and is the printed 98 at KSL 3, block 6, nibble F a transcription of 96?"
impact: low
impact_note: "the printed labels, and one cell of 0.75 dB"
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0488 — YM2413 manual KSL labels

- System: `sms`
- Component: YM2413 key-scale level
- Impact: **low** — the block-7 slopes are measured; the open points are the printed bit labels and one cell of 0.75 dB
- Source keys: see *What the references say*.

## Question

Table III-4 prints pattern `10` as 1.5 dB/oct and pattern `01` as 3 dB/oct, with D7 the high bit. The measured register values are the other way around. Is the print a documentation error, or does some package label the pins differently?

Separately: the measurement table in the same KSL note prints **98** at KSL 3, block 6, F-number nibble F. The derived table in that note, and the die schedule, give **96**, from `(64 − 16) × 2`. Which value did the chip produce? The two printed tables are not enough to tell whether 98 is a transcription error.

## Why it matters

The block-7 slopes are measured. andete filled those rows for KSL register values 1, 2 and 3, and nibble F reads 28, 56 and 112 envelope units. That is 1.5, 3 and 6 dB/oct, and it matches the die shifts (value 1 shifts right by 2). An implementation that follows the printed patterns will swap the two middle slopes.

The rest of the sweep is sparse. The one disagreeing cell is 2 envelope steps, 0.75 dB. It does not reopen the slope mapping. Treating the whole base table as `hw-measured` would hide that the capture does not show every cell, and that this cell is unknown.

## What the references say

- **andete, `results/20151216/ksl.txt` lines 343–374** — `hw-measured` on a YM2413 for the cells he filled. The block-7 row of his KSL=1 table ends at 28, KSL=2 at 56, KSL=3 at 112. The KSL=3, block 6, nibble F cell is printed as 98. https://github.com/andete/ym2413/blob/master/results/20151216/ksl.txt
- **andete, same file, lines 416–425** — the derived table. The same cell is 96. The note says the derived tables match the measurements. That sentence and the printed 98 cannot both be a clean read of one capture.
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:229-231,562-578`** — `single-source` for the base table and the shifts. Value 0 discards KSL. Value 1 shifts right by 2. Value 2 shifts right by 1. Value 3 does not shift. Base table `0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64`. Block 6, nibble F, KSL 3 is `(64 − 16) × 2` = 96.
- **YM2413 Application Manual Table III-4** — `official` print, and the bit-label conflict. Table III-5 is the 3 dB/oct grid and says to halve it for 1.5 and double it for 6. The grid matches the block-7 measurement. The bit-pattern column does not.

## How it could be settled

The block-7 slopes do not need another capture. A note in a Yamaha errata, or a second package whose register value 1 measured 56 instead of 28, would reopen the slopes. None was found.

The 98-versus-96 cell needs the raw capture behind that one point, or a remeasure of KSL 3, block 6, nibble F. Comparing the two tables already in the note does not settle it.

## Current implementation choice

none yet (no SMS FM code). The spec implements register value 1 as 1.5 dB/oct. The printed patterns are not the behaviour. The unresolved cell uses 96, the die-derived schedule. The printed 98 is not implemented. That 96 is a choice, not a measurement.
