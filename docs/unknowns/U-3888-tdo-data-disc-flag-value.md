---
system: tdo
component: "Disc volume label"
question: "Which bit of the volume flags marks a data disc on retail media, `0x01` or `0x04`?"
impact: low
impact_note: "changes the reaction to a disc change while an application runs"
filed_from: "[boot specification](../specs/3do-open-firmware-boot.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3888 — Volume flag of a data disc

- System — `tdo`
- Impact — low
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md), #905, M-3DO epic #422

## Question

Which bit of the volume flags marks a data disc on retail media, `0x01` or `0x04`?

## Why it matters

Warm DIPIR restarts the console for an ordinary disc and returns to the application for a data disc.

## What the references say

The sources conflict. `trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `utils/discdata.h:42-47` uses `0x01` (`official (vendor source)`). `trapexit/3dt@165693605f3c49af7ad44c05237b875bc7e11c57`, `docs/disc-format.md:80-88` calls that value deprecated and gives `0x04` (`single-source`).

## How it could be settled

All 622 labels in the [disc survey](../research/tdo-boot-survey.md) have flags 0, so ordinary media do not answer it. Read the flags of a known data disc, identified by hash, and observe a disc change on a stock boot.

## Current implementation choice

Stock firmware interprets the flag.
