---
system: tdo
component: "Disc boot records"
question: "How many discs have boot record `0x0F` but not `0x10`, and do their kernels accept a helper library supplied by the firmware?"
impact: medium
impact_note: "a small early class that the specified loader refuses"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3887 — Discs with only the old helper component

- System — `tdo`
- Impact — medium
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

How many discs have boot record `0x0F` but not `0x10`, and do their kernels accept a helper library supplied by the firmware?

## Why it matters

The kernel cannot start without its helper library, and the payload of the old component is unusable.

## What the references say

`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/dipir/cdromdipir.c:886-1038` (`official (vendor source)`): stock takes the functions out of the disc's kernel at fixed positions. The [boot specification](../specs/3do-open-firmware-boot.md) does not repeat the positions. §4.4 lists the 14 functions and their order for the current form.

## How it could be settled

Count the records by disc hash in survey T2. For any match, test a project-written library that follows §4.4.

## Current implementation choice

Stock firmware handles these discs. The boot specification has the open firmware refuse them.
