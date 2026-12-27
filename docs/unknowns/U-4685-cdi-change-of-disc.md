---
system: cdi
component: "drive and SLAVE"
question: "How does the system software learn that the tray was opened or the disc changed, and what does the CDIC do with a read that is under way?"
impact: medium
impact_note: "titles on more than one disc, and the return to the player's own screen"
filed_from: "[CD-i machine assembly](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4685 — Opening the tray and changing the disc

## Question

How does the system software learn that the tray was opened or the disc changed? Three parts:

1. whether the SLAVE sends a message of its own, or only answers a disc status request;
2. what the CDIC does with a read or a CD-DA command that is under way when the tray opens;
3. whether the program can open or lock the tray.

## Why it matters

A title on two discs asks for the other one and waits. If a real player announces the change and
the machine stays silent, the title waits for ever.

## What the references say

MAME at commit `6d6de13e5f38`, `src/mame/philips/cdislavehle.cpp:151`, `:332`, answers a disc status
request with the kind of disc that is in the drive at that time, and has no message of its own
for a change (emulator, read). The cdifan notes on the SLAVE name the same request and describe no
other message. Neither says anything about the tray.

## Current behaviour

The SLAVE answers when it is asked. An open tray counts as no disc. Opening the tray or removing
the disc immediately aborts any active CDIC read or seek (clearing `DBUF` bit 14 without disturbing
pending `XBUF`, chip RAM, active DMA or independent RAM sound maps) and mutes disc-sourced audio
(CD-DA and direct ADPCM) cleanly so the output drains to silence without wedging the state machine
(see also [U-4649](U-4649-cdi-cdic-error-paths.md)). Closing the tray with a disc updates SLAVE
status and accepts fresh commands normally. A program has no way to move the tray.

## How to resolve

Watch the SLAVE's channels and the CDIC registers of a real player while its tray is opened and
closed with another disc. The player's own screen in a system ROM may show what it waits for.
