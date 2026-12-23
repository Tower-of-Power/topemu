---
system: tdo
component: "Firmware handoff"
question: "Which display list, frame buffer and DSPP state does stock firmware leave at kernel entry, and when does Portfolio replace them?"
impact: medium
impact_note: "affects the picture and sound between firmware and game"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3818 — Display and audio state at handoff

- System — `tdo`
- Impact — medium
- Source and contract — [3DO board specification](../../crates/top-core/src/tdo/board.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which display list, frame buffer and DSPP state does stock firmware leave at kernel entry, and when does Portfolio replace them?

## Why it matters

If Portfolio reuses VRAM that still holds the active display list, the screen shows garbage or video DMA reads bad addresses.

## What the references say

Board note 11 says that cold boot configures video and audio. Addresses recorded in U-1078 belong to later moments of a boot. The `AUDOUT` word is already specified ([CLIO](../../crates/top-clio/src/lib.rs) note 16) and is not part of this question.

## How it could be settled

Read the display list address, video gates and DSPP state at kernel entry on a stock boot, then follow the first writes to each.

## Current implementation choice

Stock firmware decides.
