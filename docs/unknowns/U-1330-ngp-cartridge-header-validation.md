---
system: ngp
component: "Cartridge header"
question: "Which malformed licence, ID, mode and entry fields are accepted by each retail BIOS?"
impact: low
impact_note: homebrew and unusual cartridges
---
# U-1330 — Cartridge header

## Question

Which malformed licence, ID, mode and entry fields are accepted by each retail BIOS?

## Why it matters

A metadata parser can recognize a header without predicting the real firmware boot path or interpreting arbitrary characters as a model gate.

## What the references say

SNK System Programming specifies two recognition strings and field formats. RACE `main.c:169–215` checks only the common suffix and both standard mode values. The inspected BIOS binaries compare a 28-byte recognition string in the header path. The complete acceptance rules for exceptional headers were not traced. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Run synthetic cartridges varying one byte at a time through the official BIOSes. Log whether the handoff is taken and how the BIOS chooses the mode and entry address.

## Current implementation choice

Present identification fields as documented and leave acceptance and boot execution to the guest BIOS.
