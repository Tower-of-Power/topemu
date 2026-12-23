---
system: md
component: "MC68000 interrupt sampling"
question: "Which microcycles of each opcode sample a Group-1 interrupt?"
impact: medium
impact_note: interrupt latency of multiplies, shifts, and the unmapped opcodes
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0091 — Which microcycles sample a Group-1 interrupt, per opcode

- System: `md`
- Component: MC68000 interrupt sampling
- Impact: **medium** — interrupt latency of multiplies, shifts, and the rest of the unmapped opcodes
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which microcycles of each opcode carry the `IRC → IR` strobe that samples Group 1, and does any opcode sample again after its last prefetch? Separately: precise Moira does not write a multiply or shift result if that prefetch takes a bus error, and it stacks the flags the shift would have produced. Is that bus-error rule real?

## Why it matters

The Mega Drive raises the level-4 interrupt from the VDP, and a multiply or a shift in a raster handler is long enough for the edge to fall inside the instruction. Sampling before the trailing idles, rather than on the last idle, changes which instruction the interrupt is charged to. The bus-error half does not apply to the Mega Drive main bus, where `/BERR` is tied high. It does matter to any core that claims the full CPU.

## What the references say

- **crates/top-m68000/src/engine.rs §6.3** — FX68K (`fx68k@0602ee4:fx68k.sv:413-453,2105-2133`) and precise Moira `checkForIrq` (`Moira@67e7a46`) agree that Group-1 latches arm on a microcycle whose `IRC → IR` bit is set, and that this enable is not the `IR → IRD` edge. Confidence: `consensus` of those two cores. Not `hw-measured`. The transaction corpus has no IPL and cannot see the edge.
- **Same section, Class C** — `MULU` / `MULS`, register and immediate shifts, `ADD.L` / `SUB.L` to `Dn`, register `ABCD` / `SBCD` / `NBCD`, `ADDQ` / `SUBQ`, and register bit operations sample on the prefetch *before* the trailing idle run. An IPL change during those idles is not sampled by that instruction. The earlier draft put the sample on the last idle for multiply and shift; that contradicted the `ADD.L Dn` row and those two cores. "Whether any other opcode samples again after its last prefetch is unknown."
- **crates/top-m68000/src/lib.rs, new-unknowns item 7** — The multiply/shift bus-error rule (no result write, stacked flags are the ones the shift would have produced) is `single-source` (precise Moira). The review's limits section says the ordering check cannot identify an IPL latch edge.
- **crates/top-m68000/src/lib.rs claim 16** — `/IPL` must match for two consecutive clocks before it is stable. A held level 7 re-arms when the mask drops below 7. That rule is `consensus` of FX68K and Moira, and the full per-opcode sample map is still `unknown`.

## How it could be settled

A cycle-stepped diff against FX68K with IPL toggled inside the idle run, per opcode family. That ranks the cores; it is not silicon. The Mega Drive half is a self-measuring ROM: raise the H-int (HV counter as the clock) during a multiply, a shift, and one opcode from each unmapped family, and store whether the interrupt was taken before the result was visible. The bus-error half needs a machine that can assert `/BERR`. Do not schedule that half on a stock Mega Drive.

## Current implementation choice

The current choice is implemented in `crates/top-m68000/src/engine.rs` (`UopFlags::POLL`), from the poll marks in `crates/top-m68000/microprogram.json`.

Spec interim (`crates/top-m68000/src/lib.rs` §6.3): the §6.1 rows are the specified positions. Class C samples on the prefetch before the trailing idles. Do not sample again on those idles. The rest of the map, and the bus-error half, are not adopted.
