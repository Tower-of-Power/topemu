---
system: dc
component: "Holly system bus"
question: "How long do channel 2 DMA and sort DMA take, and how do they share the bus with the processor?"
impact: medium
impact_note: "frame timing of every title that submits lists by DMA"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5226 — Timing of channel 2 DMA and sort DMA

## Question

The number of bus cycles per 32-byte unit, the effect of `SB_C2DMAXL`, `SB_C2DPRYC` and `SB_BAVLWC`, how many processor cycles run between bursts, and when the end interrupt is raised relative to the last unit.

## Why it matters

Programs wait for the end-of-DMA and end-of-list interrupts. An instantaneous transfer changes the order of those events against the vertical blank.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, DMA section: describes the registers and the on-demand transfer mode (official); no cycle counts recalled.
- Hitachi, *SH7750 Series Hardware Manual*, DMAC section: gives the bus cycle of a DDT-mode transfer (official).

## How it could be settled

Hardware timing with the processor's timer unit around transfers of several sizes.

## Current implementation choice

The processor side is `top_sh7750::dmac`, which gives one 32-byte unit per request and leaves the time to its owner. Nothing charges the time yet; `sb::TaDma` only stores the registers.
