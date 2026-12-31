---
system: arcade
component: "Midway DCS DSP bus timing"
question: "Which boot and external memory cycles coincide with SPORT requests on the mono boards?"
impact: medium
filed_from: "[DSP](../../crates/top-adsp21xx/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6475 — DCS boot and external memory timing

## Question

How many clocks elapse from reset release to first issue, and where do
external PM, DM and SPORT transfers acquire the bus and sample data?

## Why it matters

Busy time can shift command acceptance around an interrupt or a refill.

## What the references say

The KI study §5 (D and P, single-source) describes boot packing and
SPORT transfers. It gives no board trace of contention or READY edges.

## How it could be settled

Measure reset, boot select, memory strobes and serial sync against CLKOUT
while changing wait counts and moving a circular buffer between memories.

## Current implementation choice

Advance one boot byte per step. Apply programmed waits after external
accesses: SYS bits 2:0 for PM (manual §10.2), the five zones of 3ffe for DM
(manual §10.3.2). An autobuffer transfer takes one clock from the program
(manual §5.11). The request synchroniser and the vector fetch clock
(§5.13.6, §5.13.8) are left out. Timing and the point at which a peripheral
sees a store remain unverified.
