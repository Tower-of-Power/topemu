---
system: 3do
component: "ARM60 soft reset"
question: "What exact `R14_svc` PC offset and `SPSR_svc` value does ARM60 latch across MADAM's 4-`MCLK` `CPURES#` pulse during CLIO soft/DIPIR reset?"
impact: medium
impact_note: "Portfolio DIPIR return context"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1021 — ARM60 R14_svc and SPSR_svc state across CLIO soft and DIPIR reset

- System — `3do`
- Impact — medium
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` note 10), M-3DO epic #422, issue #436

## Question

When MADAM drives `CPURES#` (`nRESET`) LOW for 4 `MCLK` cycles during a CLIO soft reset or DIPIR reset, what exact PC offset is saved into `R14_svc` (relative to the instruction that triggered the reset, accounting for dummy incrementing fetches while `nRESET` is LOW) and is the pre-reset `CPSR` preserved faithfully in `SPSR_svc`?

## Why it matters

Portfolio OS uses DIPIR reset to handle disc insertion and can return to the interrupted context using `R14_svc` and `SPSR_svc`. An inaccurate saved PC offset or clobbered `SPSR_svc` breaks DIPIR return paths.

## What the references say

- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2, §2.0 p.7, §3.5 p.17): states that while `nRESET` is LOW ARM60 abandons the executing instruction and performs dummy incrementing word fetches, and on release copies current PC and CPSR into `R14_svc` and `SPSR_svc`, calling the saved values undefined. Confidence: `official`.
- Opera Hardware Specification (18 Aug 1993, §6.1 p.111): states MADAM waits for the end of a CPU cycle and pulses `CPURES#` for 4 `MCLK` cycles during `DIAG-RESTART`/`SOFT-RESET`. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:829-852`): explicitly saves pre-reset `CPSR` into `SPSR_svc` and the next instruction PC into `R14_svc` on `opera_arm_soft_reset()`, noting Portfolio's DIPIR path relies on them. Confidence: `single-source (Opera)`.

## How it could be settled

Trigger a controlled CLIO soft reset on a real FZ-1/FZ-10 from a known RAM address with known `CPSR` flags, and capture `R14_svc` and `SPSR_svc` from the reset handler (or diagnostic ROM/trace) to measure the exact delta between the triggering instruction PC and `R14_svc`.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The specification adopts Opera's contract for warm/CLIO soft reset (copying the pre-reset `CPSR` to `SPSR_svc` and next PC to `R14_svc` while preserving general registers) until hardware probing measures any dummy-fetch offset.
