---
system: tdo
component: "FMV cartridge, CL450"
question: "Which CL450 program version does the cartridge ROM carry, and does it keep the documented command interface?"
impact: high
impact_note: "determines which commands and memory layouts the cartridge needs"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3741 — CL450 program in the cartridge and the level of modelling

## Question

The CL450 runs a program that the host loads. Which version is in the cartridge ROM, is it C-Cube's
standard program (2.00 to 2.FF) or a variant for 3DO, and does the 3DO driver rely on anything
outside the documented commands, such as variables in DRAM?

## Why it matters

The processor's instruction set is not public, so the program cannot be executed from documentation.
A model at command level is faithful only if the driver stays inside the documented interface.

## What the references say

- CL450 manual, preface, §10.2 and chapters 11 to 14 (`official`): documents commands, interrupts
  and DRAM variables for versions 2.00 to 2.FF, and says the program is loaded from a file supplied
  by C-Cube.
- Survey §11.3 (`official (vendor source)`): the system update in the cartridge ROM loads the
  program. It names no version.

## How it could be settled

Hash and inspect a cartridge ROM dump, compare its program header with the file format in the
manual's Appendix B, and list the commands that the driver issues.

## Current implementation choice

The [architecture decision on #903](https://github.com/Tower-of-Power/topemu/issues/903#issuecomment-8010484877)
sets the modelling boundary at the documented command interface. The standalone
`top-cl450` chip uses the standard program's protocol. U-3748 tracks its service
events and status layout. The console window still behaves as an empty slot.
