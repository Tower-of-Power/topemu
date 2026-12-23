---
system: jag
component: "Jaguar CD boot"
question: "Do discs call the CD expansion ROM at `$800000–$83FFFF` after boot, and which other undocumented CD BIOS data do they use?"
impact: medium
impact_note: "an open CD ROM must keep every address a disc uses"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3811 — CD BIOS services and boot-track entry state

- System — `jaguar`
- Impact — medium
- Source and contract — [Butch specification](../../crates/top-butch/src/lib.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Do discs call the CD expansion ROM at `$800000–$83FFFF` after boot, and which other undocumented CD BIOS data do they use?

The rest of the first question filed here is answered: the documented services, their addresses and the entry state.

## Why it matters

The CD ROM is a resident library of 19 calls, not only a loader. Its documented surface is known. A disc that uses more than that would fail under an open CD ROM.

## What the references say

The [call list](../../crates/top-core/src/jag/cd_bios.rs) has the 19 entries at `$3000`. The [CD boot specification](../specs/jag/cd-boot.md) has the memory layout, the entry state and the revision: retail units install 4.05. Atari documents no call into the ROM.

Virtual Jaguar's BIOS replacement catches jumps to `$800000` and above and describes boot code calling BIOS routines that the replacement lacks (`src/cd/jagcd_hle.c:2201-2212`, single-source). No such call was observed for the specification, which ran no commercial disc.

## How it could be settled

On stock boots of discs identified by hash, log execution and data reads in `$800000–$83FFFF`, and reads of `$3072–$3FFF`, after the boot track is entered.

## Current implementation choice

Stock CD firmware provides everything.
