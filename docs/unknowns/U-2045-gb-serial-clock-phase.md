---
system: gb
component: "Serial clock phase and external edges"
question: "What determines the exact serial sample edge during DIV reset, SC writes, clock source changes and mid-transfer disconnects across revisions?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2045 — Serial clock phase and external edges

- System — `gb`
- Impact — medium
- Source keys and contract — R-SYS #761, M-GB #742

## Question

What determines the exact serial sample edge during DIV reset, SC writes, clock source changes and mid-transfer disconnects across revisions?

## Why it matters

Cycle-sensitive serial software and a pair scheduler need to agree on which bit reached SB and when SC and IF changed.

## What the references say

[R-SYS serial](../../crates/top-core/src/gb/serial.rs) notes 1–4 cite the SameBoy DIV-derived phase model and the Mooneye DMG/MGB boot alignment test. mGBA rephases its internal bit timer from the start write. Pan Docs mentions a single CGB E disconnect transient and no full external timing matrix (single-source). Gambatte probes record phase-sensitive results for named devices.

## How it could be settled

Capture clock/data and verify SB, SC and IF around DIV/SC collisions in both CGB speed modes. Drive external pulses at controlled phases, including immediately before arming and across STOP, and capture loss of connection. Coordinate electrical and pair acceptance with #769.

## Current implementation choice

Carry local divider and serial clock phase separately using the SameBoy reference. Sample a stable disconnected input as high and accept timestamped external bits only from an endpoint.
