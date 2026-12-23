---
system: tdo
component: "Portfolio boot"
question: "Which disc kernel versions expect `R6`=`0x100` with a volume label in `R7`, and which expect `0x101` with boot data?"
impact: high
impact_note: "the wrong form stops the kernel or loses the boot volume"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3885 — Kernel entry form by Portfolio version

- System — `tdo`
- Impact — high
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Which disc kernel versions expect `R6`=`0x100` with a volume label in `R7`, and which expect `0x101` with boot data?

## Why it matters

An open firmware enters kernels of every version with one loader. On stock, the disc's bootstrap always matched its kernel.

## What the references say

`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e` (`official (vendor source)`): `src/kernel/startup.s:85-113` accepts both forms and calls the label form old. `src/kernel/main.c:205-225` takes the boot volume only from boot data, so this kernel needs the new form. `src/dipir/cdromdipir.c:824-831` passes `0x101`. The archive does not say when the form changed. That an older kernel compares `R6` with `0x100` exactly is an inference.

## How it could be settled

For each disc, identified by hash, record `R6` and `R7` at kernel entry on a stock boot, and check whether the kernel's first instructions test bit 0. Tabulate by kernel version. Then define a rule for the loader.

## Current implementation choice

Stock firmware enters the kernel. No open loader exists.
