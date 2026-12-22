---
system: pcfx
component: expansion boot
question: "What is the FX-SCSI adapter ROM and how does the firmware use it?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1720 — What is the FX-SCSI adapter ROM and how does the firmware use it

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

Is `fx-scsi.rom` only the adapter card's expansion boot ROM, and what exactly does the console BIOS check at 80780000?

## Why it matters

It decides whether TopEmu ever needs the file, and whether an absent window must read 0 or all ones.

## What the references say

- The image is 512 KiB, matching the EPROM on the adapter card documented in PC-FX_Info with its `uPD72611` controller.
- It carries an expansion-boot signature near its end that the console BIOS images also contain (inspected by hash-identified file; no bytes reproduced here).
- The pinned reference maps it only with a developer setting, and stubs the control registers.

## How it could be settled

Disassemble the BIOS probe of the window, or boot a console with the adapter fitted.

## Current implementation choice

Do not load it. The window reads 0.
