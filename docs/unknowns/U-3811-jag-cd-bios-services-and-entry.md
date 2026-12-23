---
system: jag
component: "Jaguar CD boot"
question: "Which routines and data of the CD BIOS may a game use after boot, at which addresses, and in what CPU and device state is the boot track entered?"
impact: high
impact_note: "decides whether an open CD ROM is a loader or a full service library"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3811 — CD BIOS services and boot-track entry state

- System — `jaguar`
- Impact — high
- Source and contract — [Butch specification](../../crates/top-butch/src/lib.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Which routines and data of the CD BIOS may a game use after boot, at which addresses, and in what CPU and device state is the boot track entered?

## Why it matters

A loader is a small program. A resident library with drive, streaming and error-recovery routines is a much larger one.

## What the references say

Notes 7 to 11 describe the boot-track header, the TOC at `$2C00`, `CD_switch` and the Memory Track entry at `$2404`. They do not list the CD library's entry points. They also do not say whether games carry that library or call the expansion ROM.

## How it could be settled

Extract the call list from Atari's CD manual. Check for execution or data reads in `$800000–$83FFFF` after boot-track entry on stock boots of discs identified by hash.

## Current implementation choice

Stock CD firmware provides everything.
