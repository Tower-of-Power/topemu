---
system: tdo
component: "Portfolio boot"
question: "At which offset is the Portfolio kernel entered, with which registers, stack, processor state, memory layout and boot arguments?"
impact: high
impact_note: "the open firmware must reproduce this exactly"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3815 — Kernel entry address, registers and arguments

- System — `tdo`
- Impact — high
- Source and contract — [Portfolio debugging specification](../specs/3do-portfolio-os-debug.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

At which offset is the Portfolio kernel entered, with which registers, stack, processor state, memory layout and boot arguments?

## Why it matters

The kernel learns its load address, memory size, boot volume and boot mode from the firmware. A wrong value stops it before anything appears on screen.

## What the references say

§1.2 says that the load address is stored at `0x00000028` and that the image starts with an AIF header and a 3DO header. §2.4 lists kernel fields for the boot volume name and boot flags, without saying how the firmware supplies them. U-1082 asks whether all ROMs store the load address.

## How it could be settled

Specify the entry from the archived vendor source, then compare registers and low RAM at kernel entry on stock boots with kernels of different versions.

## Current implementation choice

Stock firmware enters the kernel.
