---
system: arcade
component: "Psikyo EEPROM checks and diagnostics"
question: "Which seed fields and cabinet levels are checked at boot, and which diagnostic paths rewrite them?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6530 — Psikyo EEPROM checks and diagnostics

## Question

Which seed fields and cabinet levels are checked at boot, and which diagnostic paths
rewrite them?

## Why it matters

An incorrect power-on profile can obscure a real initialization failure or destroy
persistent scores.

## What the references say

Single-source. S:61–74,703–754 disagrees on the Dragon Blaze debug level.
S:1234–1245,1307–1311,1341–1343,1373–1375 includes game-specific images. F:1553–1577
duplicates part of the G-Taste settings. The local ce26a82d76 image has different end
blocks.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

With an isolated test EEPROM, compare first boot, warm reset and service entry for each
debug level. Vary one field at a time and record serial transaction addresses, resulting
hashes and visible errors.

## Current implementation choice

The driver of all four boards starts from the factory image of the set when no EEPROM
was kept, and from the kept 256 bytes afterwards. The factory image is never changed. No image
of Sol Divide or of Hot Debut is published, so their first start uses zeros, as the comparison
does. G-Taste
uses its published image as a whole and gets no settings from the emulator. The driver
checks only the length. The guest decides validity.
