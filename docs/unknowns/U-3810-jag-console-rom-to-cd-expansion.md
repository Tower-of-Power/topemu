---
system: jag
component: "Jaguar CD boot"
question: "How does the console boot ROM recognize the CD expansion ROM, where does it enter it, and in what machine state?"
impact: resolved
impact_note: "the stock path is known; an open CD ROM needs an open console ROM"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3810 — Console ROM entry into the CD expansion ROM

- System — `jaguar`
- Impact — resolved
- Source and contract — [Butch specification](../../crates/top-butch/src/lib.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

How does the console boot ROM recognize the CD expansion ROM, where does it enter it, and in what machine state?

## Why it matters

An open console ROM must enter a stock or open CD ROM correctly, and an open CD ROM must be accepted by a stock console ROM.

## What the references say

The [CD boot specification](../specs/jag/cd-boot.md) has the answer, observed on both retail console ROMs in an emulator. There is no separate path: the CD ROM carries the same header as a cartridge at `$800400`, `$800404` and `$800408`, passes the same check, and is entered at `$802000` in the state of a cartridge that skips the startup animation. It is an 8-bit ROM at the slowest speed.

An open console ROM therefore starts a stock CD ROM without a special case. A stock console ROM refuses an open CD ROM.

## How it could be settled

Only a check on a console remains: compare the entry state with a stock CD unit fitted. How the board selects the ROM is U-2860.

## Current implementation choice

Stock ROMs run unmodified. `Firmware::resolve` rejects a CD board with an open console ROM.
