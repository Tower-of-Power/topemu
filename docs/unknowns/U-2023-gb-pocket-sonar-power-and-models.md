---
system: gb
component: "Pocket Sonar power and host models"
question: "How do separate power transitions and later handhelds affect the sample port?"
impact: medium
impact_note: "Affected hosts may only see a blank chart"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2023 — Pocket Sonar power transitions and model compatibility

- System — `gb`
- Impact — medium
- Source keys and contract — [Pocket Sonar spec §6](../../crates/top-core/src/gb/cart/sonar.rs), #821

## Question

What does the cartridge drive with the sonar board off, unpowered or unplugged, and why do CGB and AGB hosts show a blank sonar trace? How do console-only and sonar-board power cycles affect active latches?

## Why it matters

The off-state readback and mapper reset determine whether software sees usable echoes after a transition. A model-specific constant may mask a real bus or electrical constraint.

## What the references say

On the tested CGB and AGB units, Baxter saw black with sonar on and white with it off. DMG and MGB produced useful returns. The colours suggest `$00` and possibly `$FF` respectively, but no direct off-state sample trace is published. Game Boy Museum also reports DMG/MGB compatibility and limits on later models. GBE+ initialises its held sample to zero and uses the same stream handler across host models. [Baxter, hardware observations](https://shonumi.github.io/articles/art13.html), [technical notes `4db249fe`, lines 193–206](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Pocket_Sonar.txt#L193-L206), [Game Boy Museum](https://www.gameboymuseum.com/game-boy-hardware-guide/accessories/dmg-p-ahwj%28jpn%29/bandai-pocket-sonar), [GBE+ `4db249fe`, `mmu.cpp:109–117`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/mmu.cpp#L109-L117).

## How it could be settled

Capture the same ping and read sequence on DMG, MGB, CGB and AGB with the sonar board on and off, and with the transducer unplugged. Toggle the two power sources independently and inspect cart selects, data drive, pulse state and the first sample on recovery.

## Current implementation choice

Stage 1 gives this board a DMG preference and a defined reset of volatile sample state. It leaves board-power controls and model-specific readback pending measurement.
