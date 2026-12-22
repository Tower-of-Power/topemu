---
system: tdo
component: "DSPP audio FIFOs"
question: "At what occupancy watermarks do EI/EO FIFOs trigger 3-word DMA bursts, how does 1-tick EIRAM refill contend with CPU EI writes, and how does `0x3FD` flush odd sample counts?"
impact: medium
impact_note: "pitch-shifted playback and reverb DMA channels"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1055 — DSPP FIFO DMA watermarks, consecutive-tick EI refill hazard, CPU EI queue, and 0x3FD flush

- System — `tdo`
- Impact — medium
- Source keys and contract — DSPP specification (`crates/top-dspp/src/lib.rs` §3), S-CLIO-DSPP #442, M-3DO epic #422

## Question

At what exact FIFO occupancy watermark do the 13 EI FIFOs and 4 EO FIFOs issue MADAM 3-word (6-sample) DMA bursts, what is the exact bit layout of internal DSPP FIFO status words (`0x0D0..=0x0DE`, `0x0E0..=0x0E3`) versus host `0x0380..=0x03FF`, how does the 2-halfword CPU EI write holding buffer behave under dense DSPP FIFO reads, and what happens when `0x3FD` flushes an EO FIFO whose occupancy is not a multiple of 2 samples (1 word)?

## Why it matters

High-rate pitch-shifted playback (consuming up to 2 samples per frame) and reverb/streaming output channels rely on FIFO watermarks, status flags, and `FLUSH` to avoid glitches and `DMANFW` faults.

## What the references say

Patent `WO 94/16383` (pp. 22–24, `official`) specifies 8-sample EI and EO FIFOs, a 1-tick EIRAM refill delay on pop (`0x0F0..=0x0FC`) causing consecutive-tick reads of the same FIFO to repeat the head sample, a 2-halfword CPU EI holding buffer requiring pauses after 2–4 consecutive DSPP FIFO reads, and `0x3FD` bits `3:0` forcing EO DMA requests. `Opera Hardware Specification` (§3.13.4 p. 75, §3.18.1 p. 93, `official`) specifies 3-word (12-byte) bursts for audio FIFOs and repeat-last on empty EI pop. `Opera Hardware Addresses` (p. 30, `official`) gives host `0x0380..=0x03FF` as bits `3:0` count, bit `4` underflow/overflow, bit `5` EOD/flush. Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:1145-1220`, `opera_dsp.c:308-350`) models zero-depth FIFOs with a `CPUSupply` flag and hardcoded status `2`/`1`. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/dspp/dspp.cpp:1632-1738,2130-2175`) triggers 4-sample bursts at depth `<=4`/`>=4`, returns raw depth only for status, and leaves `0x3FD` unimplemented.

## How it could be settled

Run a DSPP + ARM60 probe on real hardware that: (1) pops an EI FIFO one sample at a time and reads both `0x0D0` and host `0x0380` after each pop to observe the exact refill threshold and status bit flags; (2) reads `0x0F0` on two back-to-back ticks to confirm repeat-head; (3) pushes 1, 2, 3, and 5 samples to `0x3F0`, asserts `0x3FD`, and inspects DRAM and MADAM `CurAddr`/`CurLen`.

## Current implementation choice

Model 8-sample hardware FIFOs with 1-tick head-slot refill, repeat-last on EI underrun, 3-word (6-sample) burst triggers when EI has room for >= 6 samples (depth <= 2) or EO holds >= 6 samples (or `FLUSH` is set), and expose `{count[3:0], under/overflow[4], EOD/flush[5]}` identically on internal and host status reads.
