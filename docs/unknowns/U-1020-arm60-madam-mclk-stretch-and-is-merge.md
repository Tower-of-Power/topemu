---
system: 3do
component: "ARM60 / MADAM bus timing"
question: "What are the exact `M25M` stretch widths for `N`/`S`/`I`/`SWP`, merged `I-S`, odd-tick phase, and `nFIQ` synchroniser latency on FZ-1 and FZ-10?"
impact: high
impact_note: "Portfolio boot timer calibration and timing-sensitive titles"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1020 — MADAM/ANVIL MCLK stretching, merged I-S, and nFIQ synchroniser edges

- System — `3do`
- Impact — high
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` note 12), M-3DO epic #422, issue #436

## Question

On real FZ-1 (MADAM) and FZ-10 (ANVIL) consoles:
1. How many exact `M25M` (25 MHz, 40 ns) ticks does MADAM stretch `MCLK` LOW for each ARM60 cycle pair (`N`, `S`, `I`, back-to-back `N-N` on `STR`, `SWP` locked pair, and `I-S` merge per ARM60 Data Sheet Fig 30)?
2. Does an odd 5-tick `N` cycle shift subsequent `MCLK` edges by 1 `M25M` tick (true 5 ticks) or pad to 6 ticks (Opera's 3-ARM-cycle approximation)?
3. How many stretched/nominal `MCLK` cycles elapse between CLIO asserting `FIRQ#` (`nFIQ`) and ARM60 entering `0x1C`?

## Why it matters

Portfolio OS calibrates its timer `SLACK` register against a CPU spin loop at boot, and timing-sensitive titles (notably those that historically required Opera timing hacks) depend on real RAM/ROM/CLIO cycle lengths and FIQ latency.

## What the references say

- Opera Hardware Specification (18 Aug 1993, §2.2.1–2.2.4 pp.16–18, §2.4.4 p.28, §3.1.2 p.34, §3.11 p.69): specifies 2 ticks for `S`/`I`/`C`, 5 ticks for non-sequential RAM/MADAM/CLIO (short non-seq 3 + 2-tick DEAD cycle), 3 ticks sequential CLIO, 35 ticks ROM, 15-tick `SWP` DMA dead zone, and `FIRQ#` held steady while `MCLK` is HIGH. Confidence: `official`.
- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2, §3.4.8 p.17, §5.1 Fig 30 p.67): specifies 1-cycle `nFIQ` synchroniser (`Tsyncmin = 2`, `Tsyncmax = 3`, min FIQ latency 4 cycles, max 28 cycles) and optional merged `I-S` cycle optimization. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:97-118, 1940-1951`): rounds `N` cycles up to 6 `M25M` ticks (3 ARM cycles), does not model merged `I-S` or page-boundary breaks, and charges 0 cycles for FIQ entry. Confidence: `single-source (Opera)`.

## How it could be settled

Run a self-measuring 3DO benchmark CD-R comparing isolated loops of `ADD` (`1S`), `ADD Rd,Rn,Rm,LSL Rs` (`1S+1I`), `LDR` (`1S+1N+1I`), `STR` (`2N`), `LDM`/`STM`, `MUL` across `Rs` ranges, `SWP`, and timer-triggered `FIQ` against CLIO's hardware timer counter on FZ-1 and FZ-10; verify `MCLK` LOW stretch widths with a logic analyser on `MCLK`, `nMREQ`, `SEQ`, `FIRQ#`.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The ARM60 core emits per-cycle `(Kind::{N,S,I,C}, addr, size, dir, fetch, lock, privilege)` events and delegates exact `M25M` tick stretching to the 3DO board bus (S-MADAM).
