---
system: tdo
component: "CLIO interrupt controller"
question: "What is the exact `X25M` latency of `nFIQ` under `MCLK`-high gating, and who wins on a coincident hardware edge vs `ClrInt` write?"
impact: medium
impact_note: "tight FIQ handlers and re-entry hazards"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1047 — CLIO nFIQ MCLK-high gating, set/clear write races, and interrupt latency

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §1), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What is the exact `X25M`-tick latency from a CLIO interrupt source edge (or `SetInt`/`ClrInt`/`SetIntEn`/`ClrIntEn` write) to ARM60 `nFIQ` assertion/deassertion under `MCLK`-high gating, and who wins when a hardware interrupt edge coincides with a CPU `ClrInt` write to the same bit?

## Why it matters

Tight FIQ handlers that clear pending flags or disable/re-enable interrupt masks with minimal NOP spacing can take spurious re-entries or miss an edge if set/clear precedence or deassertion latency differs from silicon.

## What the references say

The 1993 Opera Hardware Specification (§3.11 p. 69, §3.11.1 p. 71, `official`) specifies that `nFIQ` is prevented from changing while `MCLK` is high and recommends waiting up to 3 NOPs after disabling FIQ in ARM and 1 NOP after updating CLIO enable registers before re-enabling FIQ, without specifying exact cycle latency or simultaneous hardware-set vs CPU-clear precedence. Neither Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:535-595`) nor MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:365-430,809-825`) models `MCLK`-phase gating or sub-instruction FIQ deassertion delay.

## How it could be settled

On a Green CLIO console, run a tight timer-synchronized ARM60 probe that sweeps `ClrInt0Bits` and `ClrInt0EnBits` writes against a known odd-timer underflow edge and against `MSR`/CPSR FIQ-unmask instructions, recording missed edges and spurious re-entries; optionally capture `MCLK` and `nFIQ` with a logic analyser.

## Current implementation choice

Update pending and enable latches at the CLIO write effect tick, let a coincident hardware edge win over a same-tick `ClrInt` clear (preserving edge delivery), and evaluate `nFIQ` at the next ARM60 instruction boundary.
