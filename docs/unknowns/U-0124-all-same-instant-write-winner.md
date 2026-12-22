---
system: all
component: "Dual-port write order"
question: "Which write lands when two masters store to the same dual-port location at one timestamp?"
impact: medium
impact_note: "the scheduler default is a master-id rank, not a measurement"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0124 — Which same-instant write wins on dual-port storage

- System: `all`
- Component: Dual-port write order
- Impact: **medium** — two masters writing one latch at one timestamp
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When two masters write the same dual-ported storage at the same timestamp, which write lands? The question is per resource (work RAM viewed from both CPUs, VRAM, Word RAM, a 32X framebuffer byte), not the bus-grant tie.

## Why it matters

Bus-grant ties and the reset clock phase are [U-0059](U-0059-all-same-edge-grants-reset-phase.md). A dual-port RAM can accept two writes that were each granted on their own port. The reference scheduler applies simultaneous writes in ascending master rank order. The last write supplies the overlapping byte. A title can depend on that configured order. The linter is supposed to report that dependence. It needs a hardware answer before the default can be replaced with a table.

## What the references say

- **docs/adr/0002-timebase-and-scheduling.md §8** — `TiePolicy.write` is `Rank` or a per-resource table. The default is `Rank`. Rank defaults to ascending master id: 68000, Z80, sub-68000, SH-2 master, SH-2 slave, hold engines. "Where a spec gives a real bus priority or write winner it replaces the default as a `Table` entry with its citation." No spec has given one. Confidence: the default is a decision under uncertainty, not a hardware claim (`unknown`).
- **Same ADR, §0 decision 7 and §14** — "Bus winners, same-instant write order, reset phases and synchroniser depths are configuration until U-0059 is measured." §14 then asks to file the write winner separately from the U-0059 extension (synchroniser depth and bridge order, which were added to U-0059). The review's item 6, as answered in §15, is the scenario this entry exists for: two writes to one latch at one instant, then a clear.
- **docs/research/reviews/stack-review-fable.md, as cited by U-0059** — Fixed master-id order is a design choice. That citation is about the grant tie. It is not a measurement of dual-port write data.

## How it could be settled

Per resource, a self-measuring ROM: both masters write a different byte on a swept phase, and a third observation (or the same pair, after both have finished) stores which byte survived, into save RAM or backup RAM. A result that flips with sub-clock phase is the answer, including "metastable / either". Do not treat ascending master id as that result.

## Current implementation choice

The MD scheduler and 32X COMM use rank order. With the default rank, a tied MD and SH-2 write leaves the SH-2 byte. Reverse rank leaves the MD byte. The hardware result remains unknown.

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §8): `Rank`, ascending master id, for same-instant writes. It is configuration. A spec that cites a real winner replaces it for that resource only.

## Epoch 26 development profile

Peer SDRAM writes become visible in serial turn order. MD-shared resources retain their existing same-instant ordering. See the peer contract.
