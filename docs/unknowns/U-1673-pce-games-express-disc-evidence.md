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

Require named Games Express evidence beyond generic ISO, and select firmware by verified digest and board configuration.
