---
system: mcd
component: "Gate-array stamp graphics"
question: "What do TVBA reads, H=0, V=0 and a start-while-busy do, relative to the last RAM write?"
impact: medium
impact_note: poll loops and a second start
---
# U-0233 — Graphics register latches and degenerate jobs

- System: `mcd`
- Component: Gate-array stamp graphics
- Impact: **medium** — a poll of V or TVBA, or a second start, takes the wrong path if the latch model is wrong
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What do byte writes, TVBA reads during and after a job, H=0, V=0, and a start or register write while GRON is set actually do? When do V, GRON and IRQ1 change relative to the last Word RAM write, including across reset?

## Why it matters

The manual marks TVBA write-only and says V reaches 0 when the job completes. The bulletin warns that V can already be 0 during the last line while the interrupt is raised. Cycle cost and non-owner Word RAM stalls stay in [U-0021](U-0021-mcd-gate-array-wordram-asic-timing.md). Refresh phase stays in [U-0024](U-0024-mcd-refresh-interval-japan-bios-race.md).

## What the references say

- **Hardware manual** — V counts down and reads 0 when the operation completes. Completion raises sub-CPU level 1. TVBA is labelled write-only (`official`).
- **Krikzz `asic.c`** — comments that the trace base can be read back while the job runs (`single-source`). The render note file is a RAM bus trace, not a register log.
- **BlastEm** — ignores `cd_graphics_start` while GRON is set and adds 2 to the visible TVBA word per finished line (`single-source`).
- **GPGX and jgenesis** — a new TVBA write restarts the job. jgenesis clears V only at completion and returns 0 for a TVBA read (`single-source` each).
- **ares** — refuses to start in 1M mode and reads TVBA back (`single-source`).

## How it could be settled

PRG-RAM-resident sub-CPU harness. Timestamp start, destination writes, V, GRON and IRQ1 on a logic analyser for H and V sweeps that include 0, every DOT/LINE offset, and a second TVBA write while busy. Read both byte lanes. Repeat across a sub-CPU reset and a peripheral reset with the job in flight. Calibrate a free-running gate-array counter against the sub clock.

## Current implementation choice

Step 5f supports idle configuration and the documented 2M/Sub-owned start.
Non-strict execution also accepts a 2M start under Main ownership and
waits for handoff before fetching (see [U-0021](U-0021-mcd-gate-array-wordram-asic-timing.md)).
Unsupported writes, writes while busy and zero dimensions stop before the
register effect. In comparison execution the map reads back with its
effective mask, TVBA reads zero, V decrements on each line's final packed
write, and the final write clears GRON and latches IRQ1 if enabled. Masking
and IACK clear the pending level (G7/G10 in the graphics spec). Strict
execution stops on ambiguous map/TVBA reads, V reads while GRON is set,
resets during a job, and before the last store where completion ordering
would become observable.
