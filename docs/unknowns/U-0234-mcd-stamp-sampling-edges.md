---
system: mcd
component: "Gate-array stamp graphics"
question: "Which way do rotation codes 1 and 3 turn, and what are stamp numbers 1–3, priority 3 and the two delta methods?"
impact: medium
impact_note: scaled scenes
---
# U-0234 — Stamp sampling, priority 3 and the delta methods

- System: `mcd`
- Component: Gate-array stamp graphics
- Impact: **medium** — rotation, stamp numbers 1–3 and priority 3 change pixels in any scaled scene
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which way do rotation codes 1 and 3 turn a stamp, does horizontal flip happen before that turn, are 32×32 stamp numbers 1–3 transparent, what does ASIC priority 3 write, and what are the two compensatory methods the manual names for ΔX and ΔY?

## Why it matters

The manual labels codes 90° and 270° and says two compensatory methods compute the deltas, without defining the methods. Accuracy-focused renderers agree on one transform and disagree on stamp numbers 1–3. A wrong handedness is a silent image bug. Word RAM cycle cost stays in [U-0021](U-0021-mcd-gate-array-wordram-asic-timing.md).

## What the references say

- **Hardware manual pp. 36–42** — stamp word fields, flip, the four rotation labels, and the sentence that two compensatory methods compute ΔX and ΔY (`official` for the fields and for the existence of that sentence). The methods are `unknown`.
- **GPGX, ares, BlastEm and MiSTer** — flip first, then code 1 samples `(m−y, x)` and code 3 samples `(y, m−x)` (`consensus` for that transform).
- **jgenesis** — swaps those two sample mappings (`single-source`).
- **Stamp zero** — GPGX, ares, BlastEm and jgenesis treat 32×32 numbers 1–3 as zero after masking. MiSTer tests the original 11 bits and still drops the low two bits in the art address (`single-source` for the MiSTer test).
- **Priority 3** — prohibited by the manual (`official`). The ASIC writers in GPGX, ares, BlastEm and PicoDrive keep the destination nibble (`consensus` for those writers only). The 1M CPU dot aperture is a separate conflict in the gate-array spec.

## How it could be settled

Self-checking Mode 1 image with an asymmetric stamp, all eight flip/rotation combinations, 32×32 entries 1–3 with nonzero art at address zero, and priority 3 against a known destination. Hand the buffer back for a CRC. A second pattern steps a trace vector across the signed boundary and aliases the trace, the map and the image buffer. Capture on hardware before treating either renderer as the golden.

## Current implementation choice

Step 5f uses the G3/G4 consensus arithmetic and flip-then-rotate transform
from the graphics spec. The comparison path uses effective stamp zero and
preserves the destination for PM=3. Fetches sample Word RAM as the scheduled
beat completes, including when a previous store targeted the same word.
Strict execution reports the disputed 32×32 low indices, prohibited PM=3
and reads affected by an earlier aliased store. The delta methods remain
open. The engine consumes the raw supplied deltas.
