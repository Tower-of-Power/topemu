---
system: tdo
component: "DSPP host interface"
question: "Do upper N-mem/EI host windows mirror or ignore writes, how do `DSPPDMA` (`0x17E0`) and `DSPPGW-step` behave, and is there semaphore synchronization latency?"
impact: low
impact_note: "debugger stepping, N-stack DMA and semaphore polling"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1056 — DSPP host memory mirrors, DSPPDMA (0x17E0), DSPPGW-step, and semaphore latency

- System — `tdo`
- Impact — low
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §5, register map), DSPP specification (`crates/top-dspp/src/lib.rs` register map, §5), S-CLIO-DSPP #442, M-3DO epic #422

## Question

Do upper host N-memory (`0x1C00..=0x1FFF`, `0x2800..=0x2FFF`) and EI (`0x3100..=0x31FF`, `0x3600..=0x37FF`) ranges mirror the populated 512-word N-memory and 128-word EI arrays or discard writes, how does `DSPPDMA` (`0x17E0`, MADAM CRC 15) address N-memory, what exact single-step semantics does Red/Green `DSPPGW` bit 1 (`DSPPGW-step`) provide, and is there any multi-tick synchronization delay on `SEMAPHORE` (`0x17D0`) writes?

## Why it matters

Diagnostics, debuggers, and titles that poll `SEMAPHORE` (such as Gex, Need for Speed, CPU Bach, and Sailor Moon) or upload DSPP code via N-stack DMA depend on exact host-window and semaphore behaviour.

## What the references say

`Opera Hardware Addresses` (pp. 17, 33–34, `official`) states that only `0x1800..=0x1BFF` / `0x2000..=0x27FF` (512 words) have N-memory and only `0x3000..=0x30FF` / `0x3400..=0x35FF` (128 words) have EI memory, documents `DSPPDMA` (`0x17E0`) for CRC-15 N-stack DMA, and defines Red `DSPPGW` bit 1 (`DSPPGW-step`: "when set DSPP will run until PC changes"). Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:740-780`, `opera_dsp.c:1441`, `single-source (Opera)`) mirrors `0x1800..=0x1FFF` via `addr & ~0x400` and `0x2000..=0x2FFF` via `addr & ~0x800` into a 1024-word mask, ignores `0x17D4`/`0x17E0`/`0x17E4`/`0x17F4`/`0x17F8`, and ignores `DSPPGW-step`. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:680-805`, `src/devices/cpu/dspp/dspp.cpp:2002-2025`, `single-source (MAME)`) maps 1024-word N-memory, synchronizes semaphore writes through a scheduler callback, and omits `0x17E0`/`0x17F4`/`0x17F8`/`DSPPGW-step`.

## How it could be settled

On real hardware, write sentinel instructions to `0x1C00` and `0x2800` and check whether `PC = 0` executes them; test a CRC-15 DMA transfer after setting `0x17E0`; set `DSPPGW` bit 1 alone and inspect `0x17F4` (`DSPPPC`) and `0x17F8` (`DSPPNR`); measure minimum ticks between ARM `0x17D0` write and DSPP `0x0EC` observation.

## Current implementation choice

Back 512-word N-memory and 128-word EI with address wrapping across the upper halves (`& 0x1FF` / `& 0x7F`), implement `SEMAACK` (`0x17D4`), `DSPPPC` (`0x17F4`), `DSPPNR` (`0x17F8`), and `DSPPGW-step` (run until `PC` increments/changes once, then clear bit 1), and synchronize semaphore writes at exact `X25M` ticks.
