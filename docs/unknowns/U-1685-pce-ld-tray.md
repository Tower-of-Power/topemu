---
system: pce
component: "NEC PAC tray open"
question: "Does a register tray open also remove the medium from the CD-ROM² side?"
impact: low
impact_note: affects disc and side changes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1685 — Guest tray open on the NEC PAC

- System — `pce`
- Impact — low
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirk 11

## Question

Does I02=1 remove the medium from the CD-ROM² side as well on the NEC PAC, and
what do SCSI commands answer with the tray open?

## Why it matters

Disc change and side change prompts poll both interfaces.

## What the references say

ares reports state 1 without ejecting on the NEC path and marks it unfinished.
Its Sega path and Geargrafx eject.

## How it could be settled

Open the tray by register on a NEC unit and issue test unit ready and a read.

## Current implementation choice

Eject as the Sega PAC model does; SCSI commands then report no disc.
