---
system: pce
component: "CD expansion signatures and firmware"
question: "Which CD and backup parts assert the presence strap, what is the real BRAM gate state at power-on, and which System Card and Arcade signature addresses and mirrors are driven by each revision?"
impact: medium
---
# U-1651 — CD expansion signatures and firmware

## Question

Which CD and backup parts assert the presence strap, what is the real BRAM gate state at power-on, and which System Card and Arcade signature addresses and mirrors are driven by each revision?

## Why it matters

Boot firmware uses these probes to identify attached hardware and map saved games. The board and CD device must agree about ownership of the same registers.

## What the references say

Mesen2 opens CD BRAM on power and reports 00 AA 55 03 at 18C0–18C3 for Super CD profiles. ares models card-specific ID at 18C4–18C7 with region-dependent bytes and drives 00 at Arcade register 1AFD. Tennokoe 2 teardown reports a closed BRAM gate at power. The BIOS pool did not independently identify soldered ROM, Arcade Pro or LaserActive images. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Probe FF and F7 before the boot firmware writes anything for each part combination, then compare hashes from labeled hardware revisions.

## Current implementation choice

Use the board signal and mapping contract in board.rs and the CD register contract for detailed device effects. Use actual supplied firmware when identified, with the specified Super System compatibility firmware for selected profiles.

Tennokoe 2 models the $1803 read as a gate-closing strobe with an open
data bus. The driven byte for a backup-only unit remains unverified.
