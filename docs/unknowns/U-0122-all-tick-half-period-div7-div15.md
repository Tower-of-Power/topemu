---
system: all
component: "Scheduler timebase"
question: "Do any ÷7 or ÷15 sampling points fall on a half-period the tick grid cannot represent?"
impact: medium
impact_note: such a point forces the edge unit to change before state is frozen
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0122 — Does the tick grid land on half-periods of the ÷7 and ÷15 clocks?

- System: `all`
- Component: Scheduler timebase
- Impact: **medium** — a sampling point off the grid forces the edge unit to change before any state format is frozen
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

The Mega Drive tick is 1/(3×MCLK). A clock whose period is 7 MCLK (the 68000 clock) has a half-period at 10.5 ticks. A clock whose period is 15 MCLK (the Z80 clock) has half-periods that are not integers of that tick either. Do any real sampling points of those clocks fall on a half-period the tick cannot represent, and what are the duty cycles of the ÷7 and ÷15 clocks on the board?

## Why it matters

If a spec needs a sample at a half-period, the edge unit has to be refined before savestates, movies, and the lockstep trace freeze a denominator. Refining it later splits every timestamp. If no spec needs such a point, the tick stands and this entry closes without a console. The Z80 divider of 15 itself is `consensus` (z80 spec claim B-01) and is not re-opened here. The 68000 divider of 7 is `official` as a period (MAR-32 p.54, via the ADR's citation).

## What the references say

- **docs/adr/0002-timebase-and-scheduling.md §2.1** — "Whether the tick resolves every offset a spec will need is `unknown`: a clock of 7 MCLK periods has no half-period on the tick grid (10.5 ticks). If a spec needs one, the edge unit is refined before any state format is frozen." The 68000 row is 21 ticks per clock (7 MCLK × 3). The Z80 row is 45 ticks (15 MCLK × 3). Confidence: the arithmetic is exact. Whether a sample sits at the half-period is `unknown`.
- **docs/adr/0002-timebase-and-scheduling.md §14** — "Sub-clock offsets: the duty cycle of the ÷7 and ÷15 clocks and whether every sampling point lies on the tick grid." The same section requires every CPU spec to state its sampling points as offsets inside a cycle. Those offsets are not yet written, so the grid question cannot be closed from the specs as they stand.
- **crates/top-m68000/src/lib.rs §1.1** — The E clock, which is the 68000 clock divided by 10, is specified as 6 clocks low and 4 high (`official`). That is a duty cycle of a *slower* clock, not a measurement of the ÷7 pin. It does not answer the 10.5-tick question.

## How it could be settled

First, from documents: each CPU spec states its sample offsets. If every offset is an integer number of ticks, this entry closes and no console is required. If any offset is a half-period of the ÷7 or ÷15 clock, refine the edge unit before freezing state, and confirm that edge with a logic analyser on the clock pin and the sample strobe (DTACK sample, Z80 T-state edge). A cartridge ROM cannot see inside a clock period.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §2.1): the tick stays 1/(3×MCLK). No half-period is scheduled. Do not freeze a state format that would have to be rewritten if a spec later needs one.
