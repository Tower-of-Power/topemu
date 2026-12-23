---
system: tdo
component: "Disc boot records"
question: "Do discs with boot record `0x0F` but not `0x10` boot when no helper code is loaded?"
impact: low
impact_note: "three of 465 surveyed discs"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3887 — Discs with only the old helper component

- System — `tdo`
- Impact — low
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Do discs with boot record `0x0F` but not `0x10` boot when no helper code is loaded?

## Why it matters

The payload of the old component is unusable, so the loader can only leave it out or supply its own library.

## What the references say

`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/dipir/cdromdipir.c:886-1038` (`official (vendor source)`): stock takes the functions out of the disc's kernel at fixed positions. The [disc survey](../research/tdo-boot-survey.md) found three such discs in 465. All carry kernel 0.0, which did not call the helper code during its first 3 million instructions.

## How it could be settled

Boot one of the three discs with the open firmware without helper code, and compare with a stock boot. If it fails, test a project-written library that follows §4.4.

## Current implementation choice

Stock firmware handles these discs. The boot specification proposes to load them without helper code.
