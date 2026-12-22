---
system: tdo
component: "CLIO DMA arbiter"
question: "What is CLIO's internal DMA requester priority order, and how does the 14-tick inter-burst gap interact with simultaneous FIFO requests and `DMANFW`?"
impact: medium
impact_note: "concurrent audio streaming and XBUS DMA"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1051 — CLIO internal DMA requester priority order and 14-tick inter-burst gap

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §1, §4), DSPP specification (`crates/top-dspp/src/lib.rs` §3), S-CLIO-DSPP #442, M-3DO epic #422

## Question

In what exact priority order does CLIO's internal DMA arbiter dispatch competing requests among RAM->DSPP (`0..12`), DSPP->RAM (`0..3`), RAM->DSPP N-mem (`15`), XBUS (`20`), UNCLE (`13`/`29`), and External (`14`/`30`), and how does the 14-tick non-double-buffered inter-burst gap interact with simultaneous FIFO requests and `DMANFW` errors?

## Why it matters

Under heavy multi-channel audio streaming concurrent with CD-ROM XBUS DMA, channel arbitration order and inter-burst turnaround latency determine whether any audio FIFO underruns or overflows.

## What the references say

The 1993 Opera Hardware Specification (§3.18 pp. 92–96, §5.0–5.1 pp. 108–109, `official`) explicitly notes that all CLIO DMA requests share priority level 6 at MADAM while internal CLIO priority is left as `?? Audio to CLIO, Audio from CLIO, EXP, Player, UNCLE??`, states a 14-tick inter-burst delay (12 bytes / 9 ticks burst, 12 bytes / 23 ticks sustained RAM->CLIO; 12 bytes / 11 ticks burst, 12 bytes / 25 ticks sustained CLIO->RAM), and specifies `CLIOCODE` info 6 (`DMANFW`) shuts down the offending channel and latches the first offending channel in `BADBITS[27:22]`. Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c`) does not model CLIO DMA arbitration or bursts. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/dspp/dspp.cpp:1708-1738`, `single-source (MAME)`) services the highest-numbered enabled DSPP channel first (`std::bit_width(mask) - 1`).

## How it could be settled

Arm multiple EI/EO audio DMA channels and an XBUS DMA simultaneously on real hardware with `DMAREQEN`, saturate FIFO reads/writes in a DSPP program, and inspect MADAM `CurAddr` progress and `BADBITS` underflow/overflow timestamps.

## Current implementation choice

Use a deterministic fixed internal priority (audio EO/EI channels ahead of XBUS and external channels, ascending channel index within each group) with 3-word (12-byte) audio bursts and the documented 14-tick turnaround gap.
