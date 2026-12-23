---
system: tdo
component: "Portfolio boot"
question: "Do discs run correctly on their own Portfolio kernel when a stock console would have used a newer kernel from its ROM?"
impact: high
impact_note: "decides whether these discs are inside the scope of a boot-only firmware"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3886 — Discs whose own kernel stock replaces

- System — `tdo`
- Impact — high
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Do discs run correctly on their own Portfolio kernel when a stock console would have used a newer kernel from its ROM?

## Why it matters

An open firmware without a kernel always runs the one on the disc. If that fails for many discs, the project needs an open Portfolio.

## What the references say

`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/dipir/cdromdipir.c:619-640` and `:744-874` (`official (vendor source)`): stock runs the newest of the running, disc and ROM kernels, but always requires a complete system on the disc. The archive does not say which retail ROMs hold such a kernel, nor what breaks with the older one. An old kernel may also not know later hardware such as Anvil.

## How it could be settled

Compare, by hash, the kernel version on each disc with the ROM kernel version of each firmware image. Boot the affected discs on a stock image that holds no newer kernel and compare the results.

## Current implementation choice

Stock firmware chooses the kernel.
