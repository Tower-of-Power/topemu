---
system: cdi
component: "CDIC disc interface"
question: "What are the bits of each CDIC register and the command codes the command register accepts?"
impact: high
impact_note: "no disc read, no audio play and no boot is possible without them"
filed_from: "[CDIC disc interface chip](../../crates/top-cdic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4640 — CDIC register bits and command codes

## Question

What are the bits of each CDIC register and the command codes the command register accepts?

## Why it matters

Every disc operation goes through the command, time, file and channel registers, and the buffer and control registers report what arrived. Without the bit meanings the system software cannot read a single sector.

## What the references say

cdifan, *cdichips*, `ims66490cdic.md` is the only public description. It was made by studying
the players' disc drivers, says that no datasheet or technical summary is public, and leaves
its register description section unwritten. It lists the register names and offsets and the buffer ranges only (write-up, single source).

MAME, `src/mame/philips/cdicdic.cpp` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) gives reset
values, flag bits and nine command codes. The `top-cdic` header states them in its register
map, command table and quirks. DSEL, the unused bits and the real seek time remain open.

## Current behaviour

`top_cdic::Cdic` follows the reference for the register bits and commands.
For buffer selection it uses the live CMD word, even if a
different read is running. The reference checks the active mode to play a
sector (`cdicdic.cpp:819-837`) and CMD to choose where to store it
(`:1016-1036`). UPDATE leaves the active read in place (`:1131-1134`,
`:1274-1328`). A second source has yet to confirm this distinction.

The same reference checks for a reset command twice. At the DBUF write
it starts an unfiltered read only if idle (`:1292-1307`). After storing
a sector it checks CMD again and stops for either reset code (`:1044-1051`).
Thus a program can end an existing read after its next accepted sector
just by writing CMD. It can also keep a reset read going by changing CMD.
CD-DA pack words follow both buffer bits, even when CMD has changed to
Mode 2 by then (`:1037-1043`). These are single-source behaviours.

## How to resolve

Trace register accesses on a real board. In particular, write UPDATE
during a Mode 2 audio read. Compare DBUF bit 2,
the data and ADPCM buffers and the sound with a run that leaves CMD alone.
Repeat with and without starting UPDATE through DBUF bit 15.
Also try both reset codes during a filtered read with a rejected sector
before the next match. Count sector interrupts, then try changing CMD
between starting a reset read and its first sector. For CD-DA with R–W
subcode, inspect both buffer banks after staging Mode 2.
