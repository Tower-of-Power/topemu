---
system: snes
component: "S-SMP TEST ($F0)"
question: "How does TEST bit 2 (ramDisable: $5A vs $FF) behave across board revisions, what causes wait codes 2/3 to lock silicon, and can software observe DSP steps under wait states?"
impact: low
impact_note: "hardware test suites and diagnostic probes."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1552 — S-SMP TEST ($00F0) bit 2 (ramDisable), wait-state glitches, and DSP cadence

- System — `snes`
- Impact — low
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §2.1), S-DSP specification (`crates/top-sdsp/src/lib.rs` §11), S-SNES-APU #852

## Question

How does `TEST` (`$00F0`) bit 2 (`ramDisable`) behave across discrete `CXP1100Q-1` versus integrated `S-APU` / `1CHIP` silicon (`$5A` vs `$FF` readback), what exact internal clock-gating failure causes wait-state codes `2` (`10` clocks) and `3` (`20` clocks) to hang real hardware, and can any software observe S-DSP stepping under non-zero `TEST` wait states?

## Why it matters

Hardware test suites (such as blargg's `spc_test`) and diagnostic homebrew probe `TEST` (`$00F0`) wait states and timer gating; additionally, Mesen2 and ares disagree on bit 2 (`ramDisable`) and on how many S-DSP steps advance during a slowed S-SMP cycle.

## What the references say

Mesen2 (`20ba206c`: `Core/SNES/SpcTypes.h:69`, `Core/SNES/Spc.cpp:154–172,288–304`) leaves bit 2 unimplemented (`Unknown`), uses wait-state cycle counts `{2, 4, 10, 20}` with timer increments `{2, 4, 8, 16}`, and calls `_dsp->Exec()` only once per S-SMP bus cycle regardless of wait state. ares (`f14ca405`: `ares/sfc/smp/io.cpp:91–103`, `memory.cpp:1–10`, `timing.cpp:1–25`) and bsnes v115 model bit 2 (`ramDisable`) as blocking ARAM writes and returning `$5A` (`$FF` on SNS-101 / mini-SNES) on ARAM reads, use the same `{2, 4, 10, 20}` / `{2, 4, 8, 16}` tables, and advance S-DSP once per `2` S-SMP input clocks (`24` resonator ticks), so wait-state cycles of `4`/`10`/`20` input clocks advance S-DSP by `2`/`5`/`10` steps.

## How it could be settled

Run a targeted `TEST` (`$00F0`) probe ROM on `SHVC-CPU-01`, `SNS-CPU-GPM`, `1CHIP`, and `SNS-101` hardware that exercises bit 2 (from IPL/I/O-safe context), wait-state code `1` (`4` input clocks) while sampling `VxENVX`/`ENDX` to confirm S-DSP steps twice per slowed S-SMP cycle, and documents code `2`/`3` lockup thresholds.

## Current implementation choice

Advance S-DSP strictly on its hardware clock divider (`1` step per `2` S-SMP input clocks = `24` resonator ticks, matching real silicon and ares) and use the consensus `{2, 4, 10, 20}` CPU / `{2, 4, 8, 16}` timer tables. Keep `TEST` bit 2 (`ramDisable`) documented as a board-revision quirk (`$5A` on discrete S-SMP / `$FF` on `SNS-101` when modelled; omitted in Mesen2).
