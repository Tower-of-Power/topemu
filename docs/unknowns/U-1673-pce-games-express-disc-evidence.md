---
system: pce
component: "Games Express"
question: "Which pressings share the strong Games Express signatures, and which combinations of card revision and Super hardware complete boot?"
impact: medium
impact_note: "resolver admission and boot combinations."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1673: Games Express pressing coverage and boot

## Question

Which pressings share the strong Games Express signatures, and which combinations of card revision and Super hardware complete boot?

## Why it matters

Many unrelated CD formats have a primary ISO-9660 descriptor. A false positive selects the wrong system or firmware.

## What the references say

Mesen2 uses generic ISO prefix evidence, while Mednafen requires the Hacker marker or a second per-sector fingerprint. Ares identifies two distinct firmware images; both local digests were verified. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Run the bounded resolver and a firmware boot witness for each admitted combination on owner-supplied media. Record disc and firmware hashes and the exact signal that matched.

## Current implementation choice

Require specific Games Express evidence and select the firmware revision by
normalized size and SHA-1. Admit blue and green cards in Japanese PC Engine
profiles with IFU-30, Super CD-ROM² or Duo. Synthetic witnesses cover slot
mirroring and CD RAM ownership for each combination. Commercial boot results
remain open.
