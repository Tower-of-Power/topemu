---
system: md
component: "Main-bus open lanes"
question: "What does each undriven 68000 lane return on an acknowledged float, and which bits stick after which driver?"
impact: medium
impact_note: "denied Z80, empty expansion and status bits are visible"
---
# U-0140 — What each undriven 68000 lane returns, and how long it holds

- System: `md`
- Component: Main-bus open lanes
- Impact: **medium** — denied Z80 reads, empty expansion and status bits are visible to games
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On an acknowledged read that does not drive one or both data lanes, what value does the 68000 sample on each lane, which previous driver left it, and how does that residue change with idle time? The regions in question are empty expansion (`$400000–$7FFFFF`), a denied Z80 aperture, the I/O and control pages outside a driven bit, and the VDP status and unused-port lanes. Do VA5 and VA6 stick bits that other boards do not?

## Why it matters

A byte or word read of these addresses is a normal terminated cycle. Games and bus tracers treat the returned word as data. Collapsing every float to the last prefetch, to `$0000`, or to `$FFFF` fails different titles. The bus spec keeps a per-target mask and a profile residue source. It does not claim one physical matrix.

## What the references say

- **Charles MacDonald, Sega Genesis hardware notes §1** — On his sample, unused `$400000–$7FFFFF` reads return the high byte of the next instruction and a zero low byte. A denied `$A00000–$A0FFFF` read does the same, including addresses that lock up once the sound bus is granted. Writes are ignored. Confidence: `hw-measured` for that sample. It is one board, not a decay curve.
- **Kabuto, hardware notes, “The VDP ports”** — Reading `$C00018` / `$C0001C` often returns the prefetched opcode and sometimes `$FFFF`. Status bits 15–10 are residual, typically the next opcode’s high bits, sometimes all ones. Confidence: `hw-measured` for those VDP reads. It does not transfer to expansion or the Z80 aperture.
- **BlastEm `1935a96`, Genesis Plus GX `2499cd3`, jgenesis `c00da91`** — Prefetch, last-read, and “duplicate the selected byte” policies disagree. Confidence: `single-source` each. None is a decay measurement.
- **../../crates/top-core/src/md/board.rs, open bus** — The baseline is a per-target mask plus a prefetch fallback. Power-on residue stays [U-0010](U-0010-md-power-on-undefined-state.md) and [U-0012](U-0012-md-board-revision-fingerprint-behaviours.md). This question is the lane matrix after some driver has already run.

## How it could be settled

A self-measuring ROM plants different values in the next prefetch, the last data read, and an interposed Z80 transfer. It then waits a swept idle interval and samples even, odd and word reads of empty expansion, a denied Z80 address, `$A10020`, `$A11300`, VDP status and `$C00018`. Store the words in save RAM. Repeat on a recorded VA5, VA6 and at least one TMSS board. A logic analyser on D15–D0 during `/AS` low is the confirming instrument.

## Current implementation choice

The current choice is implemented in `crates/top-core/src/md/board.rs` (`Object::Residue` and `StorageChange::Residue`).

The bus spec’s interim is a per-target mask with a prefetch fallback, and MacDonald’s zero-low observation kept as a candidate for the regions he measured. It is not a claim that every board decays the same way.
