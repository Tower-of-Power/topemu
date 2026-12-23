---
system: tdo
component: "DIPIR"
question: "Which RAM may ROM DIPIR use after a soft reset, what does it return to the interrupted system, and what happens when the disc is a different one?"
impact: resolved
impact_note: "contract specified; a stock comparison remains"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3816 — Warm DIPIR service: RAM use and return

- System — `tdo`
- Impact — resolved
- Source and contract — [3DO drive specification](../../crates/top-machine-tdo/src/drive.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which RAM may ROM DIPIR use after a soft reset, what does it return to the interrupted system, and what happens when the disc is a different one?

## Why it matters

The service runs in the middle of a live system. Using the wrong memory or returning the wrong result breaks the game or the media change.

## What the references say

Answered by §7 of the [boot specification](../specs/3do-open-firmware-boot.md) (`official (vendor source)`): preserved registers, resident range, result codes, decision order and changed-disc handling. The archive lacks the ROM's reset code, so the step between the reset and the resident entry is inferred from what the caller needs.

## How it could be settled

Specify the service from the archived vendor source. Check with a RAM comparison before and after a warm DIPIR on a stock boot.

## Current implementation choice

Stock firmware provides the service.
