---
system: snes
component: "Super FX bus conflicts and reset"
question: "What do S-CPU RAM reads/writes do when `G = 1, RAN = 1`, at what cycle does a `RON`/`RAN` stall pause/resume, and does warm reset preserve Game Pak RAM?"
impact: medium
impact_note: "concurrent S-CPU/GSU access and reset behavior."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3028 — Super FX RAM conflict bus value, RON/RAN stall boundary and warm-reset RAM

- System — `snes`
- Impact — medium
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

When the S-CPU accesses Game Pak RAM while `SFR.G == 1` and `SCMR.RAN == 1`, does a read return S-CPU MDR (open bus) or `$00`/`$FF` and are S-CPU writes dropped or committed; when `RON`/`RAN` clears mid-instruction, does the GSU stall at the exact bus cycle or between instructions; and does a warm console reset preserve Game Pak RAM and cache RAM?

## Why it matters

Concurrent S-CPU/GSU synchronization, mid-frame `RON`/`RAN` hand-offs and reset-survival checks depend on exact conflict and stall boundaries.

## What the references say

On S-CPU RAM conflict (`G == 1 && RAN == 1`), Mesen2 (`GsuRamHandler.h:19–46`) returns `$00` on reads (with an open-bus TODO) and drops writes; ares and bsnes v115 (`bus.cpp:36–43`) return S-CPU MDR on reads but let writes through to RAM unconditionally; MAME 0.289 (`sfx.cpp:149–161`) returns `$FF` on reads and drops writes. On GSU stalls (`RON == 0` or `RAN == 0`), Mesen2 (`Gsu.cpp:395–413,608–615`) sets wait flags and halts before the next instruction dispatch, ares/bsnes (`memory.cpp:3–35`) spin-wait inside `read`/`write` stepping 6 clocks at a time, and MAME does not stall. On warm reset, Mesen2 (`Gsu.cpp:467–479`) re-initializes the 512-byte cache RAM and preserves Game Pak RAM, whereas MAME (`sfx.cpp:40–43`) zeroes Game Pak RAM.

## How it could be settled

Probe `$70:0000` reads/writes from the S-CPU while a GSU loop runs with `RAN = 1` (with distinct MDR bytes on the bus), toggle `RON`/`RAN` mid-instruction while timing completion, and verify non-battery Game Pak RAM bytes across a console `/RESET` pulse.

## Current implementation choice

Follow Mesen2: S-CPU RAM conflict reads return `$00` and writes are ignored, `RON`/`RAN` wait flags pause the GSU until `SCMR` restores ownership, and warm reset resets GSU registers/cache RAM while preserving Game Pak RAM (`crates/top-core/src/snes/chips/superfx.rs`, §7 and §9).
