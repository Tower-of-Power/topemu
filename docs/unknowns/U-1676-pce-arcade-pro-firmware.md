---
system: pce
component: "Arcade Card Pro ROM"
question: "What are the size and SHA-1 of the Pro card ROM, and does it differ from the Super System Card 3.0 Japan image?"
impact: low
impact_note: "the 3.0 image serves as compatibility firmware."
filed_from: "issue #574"
---
# U-1676: Arcade Card Pro ROM identity

## Question

What are the size and SHA-1 of the ROM on the Arcade Card Pro, and does it differ from the Super System Card 3.0 Japan image?

## Why it matters

A host selects boot firmware by hash. A different Pro ROM would change the boot path and signature reads on original CD-ROM² units.

## What the references say

The owner-supplied BIOS pool holds no image identified as an Arcade Card Pro dump (confidence: local file inventory). The acceptance for this card states that it supplies the Japanese 3.0 BIOS (confidence: project requirement).

## How it could be settled

Dump a labeled Arcade Card Pro and compare its SHA-1 with the pool rows in [the board specification](../../crates/top-core/src/pce/board.rs).

## Current implementation choice

The Pro card takes the Super System Card 3.0 Japan image as compatibility firmware, SHA-1 `79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c`. The core accepts any 256 KiB image for the role; the host checks the hash.
