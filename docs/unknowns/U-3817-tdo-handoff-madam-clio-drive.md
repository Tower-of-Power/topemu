---
system: tdo
component: "Firmware handoff"
question: "Which `MCTL`, `SLTIME`, fence, interrupt, timer, watchdog, reset-cause and drive settings does stock firmware leave at kernel entry, and which does the kernel set itself?"
impact: medium
impact_note: "settings that the kernel assumes must come from the open firmware"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3817 — MADAM, CLIO and drive state at handoff

- System — `tdo`
- Impact — medium
- Source and contract — [3DO board specification](../../crates/top-core/src/tdo/board.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which `MCTL`, `SLTIME`, fence, interrupt, timer, watchdog, reset-cause and drive settings does stock firmware leave at kernel entry, and which does the kernel set itself?

## Why it matters

A running watchdog that nobody services resets the machine. A missing timer or bus setting changes speed or stops the CD driver.

## What the references say

Board notes 8 to 11 and the CLIO and MADAM specifications give fields and reset values. They do not say who writes most of them between reset and the first Portfolio task. For the timer slack, board note 9 names the firmware and CLIO note 7 names Portfolio.

## How it could be settled

Record register writes with their PC on a stock boot, split at kernel entry.

## Current implementation choice

Stock firmware decides.
