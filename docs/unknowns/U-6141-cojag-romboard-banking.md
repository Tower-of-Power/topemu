---
system: arcade
component: "CoJag 64-bit ROM board banking"
question: "How do ROM-board bank writes behave on partial populations (fishfren) and why does fishfren write to 04D001F0/04D003F0 in service mode?"
impact: medium
impact_note: "Fishin' Frenzy and Freeze ROM-board prototypes"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6141 — 64-bit ROM-board banking edges, mirrors, and fishfren 04D001F0 writes

## Question

On the R3041 16 MiB 64-bit ROM board (`cojagr3k_rom`), what is the exact bank-switch latency and reset state for `GPIO4` (`04F17800` bit 0, graphics bank) and `misc_control` (`06000000` bits 3:1, sound bank), how do unpopulated sockets mirror (as in *Fishin' Frenzy*'s 4 MiB high bank), and what hardware responds—if any—to *Fishin' Frenzy*'s service-mode writes at `04D001F0` and `04D003F0`?

## Why it matters

*Fishin' Frenzy* and *Freeze* are the only CoJag prototypes that run without an IDE hard drive, making them key bring-up targets for the R3041 CPU and 64-bit ROM bus. Mis-decoding bank mirrors or service-mode writes can corrupt assets or hang service menus.

## What the references say

M1 407–428, 463–474, 616–621, 740–752, 1148–1153, 2190–2216 (`single-source (MAME)`) maps two 4 MiB graphics banks (`romboard + 0x800000`, stride `0x400000`) via `GPIO4` bit 0 and eight 2 MiB sound banks (`romboard + 0x000000`, stride `0x200000`) via `misc_control` bits 3:1, copies `0x800000..0xBFFFFF` to `0xC00000..0xFFFFFF` in `fishfren`, and notes an unresolved TODO for `fishfren` accessing `04D001F0..04D001F7` and `04D003F0..04D003F7` when entering service mode (asking whether it is a write-only IDE mirror or benign bug).

## How it could be settled

Inspect a `cojagr3k_rom` daughterboard PCB/schematic (checking address-line strapping for 4 MiB vs 8 MiB ROMs and IDE decode `A20` don't-care bits) and trace *Fishin' Frenzy* service-mode entry.

## Current implementation choice

No driver yet. Plan maps `GPIO4` bit 0 and `misc_control` bits 3:1 to the 16 MiB ROM region (duplicating `fishfren`'s 4 MiB upper bank into both slots) and logs writes to `04D001F0`/`04D003F0`.
