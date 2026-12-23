---
system: all
component: "Bus cycle effect edge"
question: "On each bus and target, where does a write become visible and where is read data sampled?"
impact: high
impact_note: "every cross-port observation is timed from this edge"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0120 — Where a bus write becomes visible, and where a read is sampled

- System: `all`
- Component: Bus cycle effect edge
- Impact: **high** — every cross-port observation is timed from this edge
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On each bus and each target, at which edge of the cycle does a write become visible on another port, and at which edge is read data sampled? The scheduler's table currently uses the end of the cycle as a placeholder.

## Why it matters

A 68000 write to a VDP register, a Z80 write to the YM2612, and an SH-2 write to a framebuffer all have to name this edge or the lockstep trace records the change at the wrong time. Two cores that agree on the architectural result and disagree on the edge will fail a mid-cycle cut. Same-instant *ties* between two writers are [U-0124](U-0124-all-same-instant-write-winner.md). What a reset does to a cycle already granted is [U-0123](U-0123-all-reset-between-grant-and-effect.md).

## What the references say

- **docs/adr/0002-timebase-and-scheduling.md §0 decision 4 and §4.2** — A bus cycle is a transaction with `grant < effect ≤ end`. "The target changes at effect, exactly once. The effect edge is a table entry, `placeholder` = end." Latched at grant: decoded target, address, size, write data, and the three times. Retained at effect: read data and status. Confidence: the placeholder is a design choice. The hardware edge per bus and target is `unknown`.
- **Same ADR, §14** — "The effect edge per bus and target: where a write becomes visible on another port, where read data is sampled" is filed here. "Every bus spec its effect offset" is a follow-up the CPU and bus specs have not discharged.
- **docs/adr/0002-timebase-and-scheduling.md §15 item 4** — The review required effect and delivery to be independent of port count. The ADR answered with the effect edge. It did not claim a measured offset for any Mega Drive, Mega CD, or 32X target.

## How it could be settled

Per bus, a self-measuring ROM: one CPU writes a location the other can observe (VDP status bit, YM2612 busy, a shared RAM byte, a 32X framebuffer byte) and the observer samples as tight as its clock allows, storing the first timestamp at which the new value appears, in save RAM or Mega CD backup RAM. A logic analyser on the write strobe versus the receiving port is the confirming instrument. Do not leave `effect = end` in a spec that has measured a different strobe.

## Current implementation choice

The current choice is implemented in `crates/top-core/src/md/scheduler.rs` (`timing_with_refresh`) for the Mega Drive buses.

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §0 and §4.2): `effect` is a per-target table entry, and the placeholder is the end of the cycle. `grant < effect ≤ end`. The target changes once. A spec that knows an earlier strobe moves the table entry; it does not add a second write.

The MD composition uses a provisional VDP source beat of six master
clocks with the sample at its end. The VDP adaptor can retain a sampled
word across a refresh slot and releases its hold when the final word
enters the FIFO. An open CPU data-port beat resolves on the first
eligible CPU edge strictly after the VDP slot makes it ready. Port
effects at the same reference tick as a raster transition are sampled
against the previous counter, then applied before rendering that dot.
These are scheduler choices pending the indicated pin captures.
