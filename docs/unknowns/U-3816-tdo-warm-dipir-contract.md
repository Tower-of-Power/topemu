---
system: tdo
component: "DIPIR"
question: "Which RAM may ROM DIPIR use after a soft reset, what does it return to the interrupted system, and what happens when the disc is a different one?"
impact: high
impact_note: "the Portfolio driver enters this service during every boot"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3816 — Warm DIPIR service: RAM use and return

- System — `tdo`
- Impact — high
- Source and contract — [3DO drive specification](../../crates/top-core/src/tdo/drive.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which RAM may ROM DIPIR use after a soft reset, what does it return to the interrupted system, and what happens when the disc is a different one?

## Why it matters

The service runs in the middle of a live system. Using the wrong memory or returning the wrong result breaks the game or the media change.

## What the references say

U-1078 says that the Portfolio driver acknowledges the media flag and requests a soft reset into ROM DIPIR. U-1021 covers the saved PC and status. CLIO note 15 gives the device latches. Reserved RAM, the result value and changed-disc handling are not described.

## How it could be settled

Specify the service from the archived vendor source. Check with a RAM comparison before and after a warm DIPIR on a stock boot.

## Current implementation choice

Stock firmware provides the service.
