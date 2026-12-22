---
system: gb
component: "Barcode Boy optical decode"
question: "Which short codes work, and can the reader signal a failed decode on the wire?"
impact: medium
impact_note: "Format and error handling affect scan fixtures"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2020 — Barcode Boy short codes and failed decodes

- System — `gb`
- Impact — medium
- Source keys and contract — [Barcode Boy spec §3 and §5](../../crates/top-core/src/gb/barcode.rs), #821

## Question

Can the scanner decode JAN/EAN-8 or UPC? Does an invalid GS1 check digit, an incomplete pass or a reverse swipe result in silence, a different payload or an explicit error?

## Why it matters

Fixtures need to distinguish failed optical acquisition from valid data that a title rejects for its own reasons. Short codes could change the wire length or require padding defined by the scanner.

## What the references say

Baxter reports duplicate thirteen-digit records and documents shipped codes with several prefixes. Each of the 33 complete numbers in that list satisfies the GS1 check-digit rule. GBE+ reads 13 raw bytes and applies no GS1 validation, which gives no evidence about the optical decoder. The Battle Space guide explicitly leaves the eight-digit format unconfirmed. A repair report documents the game's reading-error screen without a wire capture. [Baxter, technical notes `4db249fe`, lines 88–109 and 123–234](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Barcode_Boy.txt#L88-L234), [GBE+ `4db249fe`, `sio.cpp:1846–1866`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/sio.cpp#L1846-L1866), [GS1 check digit](https://gs1.ro/en/check-digit-calculator), [Battle Space guide](https://gb.pocketgamer.info/gameguide/battle_space/), [hardware repair report](https://www.reddit.com/r/Gameboy/comments/nkzgcp/does_anyone_have_a_barcode_boy_im_attempting_to/).

## How it could be settled

Print synthetic codes that differ only by check digit and use matched EAN-13, EAN-8 and UPC symbols. Compare serial activity on multiple swipes in both directions. Use malformed bars, partial passes and no card as controls. Record whether the error is inferred by guest timeout or signalled by actual reader data.

## Current implementation choice

Stage 1 accepts decoded thirteen-digit fixtures verbatim and covers only the observed two-record frame length. A missed scan produces no event.
