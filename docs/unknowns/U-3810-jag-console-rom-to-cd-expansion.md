---
system: jag
component: "Jaguar CD boot"
question: "How does the console boot ROM recognize the CD expansion ROM, where does it enter it, and in what machine state?"
impact: medium
impact_note: "blocks an open expansion ROM and any mix of open and stock ROMs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3810 — Console ROM entry into the CD expansion ROM

- System — `jaguar`
- Impact — medium
- Source and contract — [Butch specification](../../crates/top-butch/src/lib.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

How does the console boot ROM recognize the CD expansion ROM, where does it enter it, and in what machine state?

## Why it matters

An open console ROM must enter a stock or open CD ROM correctly, and an open CD ROM must be accepted by a stock console ROM.

## What the references say

Note 9 separates the roles of the two ROMs and maps the expansion ROM at `$800000`. It does not say whether that ROM uses the cartridge header at `$400` and `$404` or passes the cartridge check.

## How it could be settled

Look for the expansion header in Atari's CD documentation. Otherwise record the console ROM's reads of `$800000–$8007FF` and its jump target during a stock CD boot.

## Current implementation choice

Stock ROMs run unmodified. `Firmware::resolve` rejects a CD board with an open console ROM.
