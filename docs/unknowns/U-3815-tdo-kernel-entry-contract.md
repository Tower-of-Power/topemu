---
system: tdo
component: "Portfolio boot"
question: "At which offset is the Portfolio kernel entered, with which registers, stack, processor state, memory layout and boot arguments?"
impact: resolved
impact_note: "entry specified for the archived kernel; the boot form by version is U-3885"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3815 — Kernel entry address, registers and arguments

- System — `tdo`
- Impact — resolved
- Source and contract — [Portfolio debugging specification](../specs/3do-portfolio-os-debug.md), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

At which offset is the Portfolio kernel entered, with which registers, stack, processor state, memory layout and boot arguments?

## Why it matters

The kernel learns its load address, memory size, boot volume and boot mode from the firmware. A wrong value stops it before anything appears on screen.

## What the references say

Answered for the kernel in the archive by §4.3 and §5 of the [boot specification](../specs/3do-open-firmware-boot.md) (`official (vendor source)`): entry at the first byte of the image, supervisor mode with interrupts masked, R6 to R8 as arguments, 8 KiB of stacks below the image, and low-memory words. The form of R6 and R7 depends on the kernel version, which is [U-3885](U-3885-tdo-kernel-entry-form-by-version.md). U-1082 asks whether all ROMs store the load address.

## How it could be settled

Compare registers and low RAM at kernel entry on stock boots with the specification.

## Current implementation choice

Stock firmware enters the kernel.
