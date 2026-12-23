---
system: tdo
component: "Portfolio boot"
question: "Which entry form and placement do disc kernels need whose version is not in the survey, above all between 23.10 and 24.225?"
impact: low
impact_note: "settled for the seven surveyed kernels"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3885 — Kernel entry form by Portfolio version

- System — `tdo`
- Impact — low
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Which entry form and placement do disc kernels need whose version is not in the survey, above all between 23.10 and 24.225?

## Why it matters

An open firmware enters kernels of every version with one loader. On stock, the disc's bootstrap always matched its kernel.

## What the references say

The [disc survey](../research/tdo-boot-survey.md) ran the start of all seven kernel images found on 465 discs. Versions 0.0, 20.20, 20.21, 21.10 and 23.10 need `0x100` with the label. Versions 24.225 and 24.226 need `0x101` with boot data. This agrees with the vendor source of the version 24 kernel (`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/kernel/startup.s:85-113`, `src/kernel/main.c:205-225`, `official (vendor source)`). Versions between 23.10 and 24.225 were not seen.

## How it could be settled

Finish the survey. If another version appears, run its start with both forms. Confirm one disc per version on a stock boot.

## Current implementation choice

Stock firmware enters the kernel. No open loader exists.
