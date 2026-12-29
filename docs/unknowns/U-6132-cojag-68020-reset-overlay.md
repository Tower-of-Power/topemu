---
system: arcade
component: "CoJag 68EC020 reset overlay"
question: "How does EC20X32 supply 68EC020 reset vectors at 000000–000007 and what does misc_control bit 0 (XBUS) switch?"
impact: high
impact_note: "68EC020 cold boot and exception vectors"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6132 — EC20X32 reset vector overlay and misc_control XBUS select

## Question

How does the `EC20X32` (`A053448`) `XC7354` CPLD redirect MC68EC020 reset fetches at `000000–000007` to the program EPROM at `800000`, when does the overlay disengage, and what hardware path does `misc_control` bit 0 (`0 = XBUS`) control?

## Why it matters

MC68EC020 fetches initial SSP and PC from `000000–000007`, which belongs to shared DRAM during normal execution. Copying ROM bytes into DRAM at reset (as MAME does) alters initial DRAM contents and cannot model reset-time writes or `VBR`/overlay transitions accurately.

## What the references say

M1 453–461 copies `0x400` bytes from the `maincpu` ROM region into `sharedram[0..0x100]` in `machine_reset()` for non-R3000 machines. M1 584–590, 599–605 document `misc_control` bit `D0` as "shared memory select (0=XBUS)" without modelling any decode change on write. Both `single-source (MAME)`. Retail Jaguar instead mirrors `ROM0` across the 24-bit space until the first `MEMCON1` write (J, `official` for retail Jaguar only).

## How it could be settled

Inspect the `EC20X32` (`A053448`) schematic in TM-405 Chapter 5 or trace `A23..A0`, `/ROMCS`, and `/RAMCS` during the first bus cycles after `DS1232` reset release on a 68EC020 CoJag board.

## Current implementation choice

No driver yet. Plan keeps reset vector redirection as an explicit board-decode state rather than mutating DRAM on reset once hardware behaviour is confirmed.
