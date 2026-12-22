---
system: 32x
component: "SH-2 BSC"
question: "Do the SH-2 BSC reset defaults insert waits on top of external WAIT in the window before the boot ROM programs them (if it does)?"
impact: medium
impact_note: "boot-window timing only"
---
# U-0039 — Whether BSC reset defaults add waits before boot-ROM programming

- System: `32x`
- Component: SH-2 BSC
- Impact: **medium** — boot-window timing only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do the SH-2 BSC reset defaults insert waits on top of external WAIT in the window before the boot ROM programs them (if it does)?

## Why it matters

Companion to the boot-ROM programming unknown: even a correct final BSC state leaves the reset-to-boot window unspecified. Boot-time code (including the CD32X _CD_ handshake staging) runs in that window.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.1 and §9 item 14** — reset defaults were not copied out; 'If the boot ROM leaves a non-zero wait and Sega's sentence is about the pin rather than the register, the costs could be low (`unknown`; do not fix it by guessing).'

## How it could be settled

Document route: copy BSC reset values from the SH7604 hardware manual register tables, then combine with the boot-ROM programming answer (separate unknown). Hardware confirmation only via reset-window bus capture on a logic analyser if the documents disagree.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
