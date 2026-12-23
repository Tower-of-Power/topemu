---
system: tdo
component: "Portfolio boot"
question: "Do discs run correctly on their own Portfolio kernel when a stock console would have used a newer kernel from its ROM?"
impact: medium
impact_note: "decides whether these discs are inside the scope of a boot-only firmware"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3886 — Discs whose own kernel stock replaces

- System — `tdo`
- Impact — medium
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Do discs run correctly on their own Portfolio kernel when a stock console would have used a newer kernel from its ROM?

## Why it matters

An open firmware without a kernel always runs the one on the disc. If that fails for many discs, the project needs an open Portfolio.

## What the references say

`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/dipir/cdromdipir.c:619-640` and `:744-874` (`official (vendor source)`): stock runs the newest of the running, disc and ROM kernels, but always requires a complete system on the disc.

The [disc survey](../research/tdo-boot-survey.md) found a replacement kernel, version 22.10, only in the FZ-10E Anvil image. It replaces the kernel of the 316 surveyed discs whose record says 0.16. No such record was found in the FZ-1 images, so those discs probably run on their own kernel there (inference).

## How it could be settled

Compare, by hash, the kernel version on each disc with the ROM kernel version of each firmware image. Boot the affected discs on a stock image that holds no newer kernel and compare the results.

## Current implementation choice

Stock firmware chooses the kernel.
