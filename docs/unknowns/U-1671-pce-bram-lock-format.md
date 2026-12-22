---
system: pce
component: "Backup RAM"
question: "What does each model return at $1807, which value of D7 locks, and which header/default lock does each System Card establish?"
impact: medium
impact_note: "save detection, initialization and access."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1671: BRAM lock and System Card format revisions

## Question

What does each model return at $1807, which value of D7 locks, and which header/default lock does each System Card establish?

## Why it matters

Backup detection and capacity accounting can diverge; rewriting an existing header can harm saved data.

## What the references say

Mesen2 opens BRAM initially, locks at $1803 or a D7=0 write and seeds HUBM with $A0 at byte 5. Mednafen and MAME start locked, unlock on D7=1, and seed $88; MAME attributes $88 to BIOS formatting. Geargrafx and MAME read a BRAM status at $1807. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Initialize blank BRAM with the firmware UI per revision, record the eight header fields and inspect bank gating after each read/write order. Keep any unrelated save data out of the witness.

## Current implementation choice

Use $88 on a new store with a zeroed body, preserve existing data, and follow the primary lock and readback model.
