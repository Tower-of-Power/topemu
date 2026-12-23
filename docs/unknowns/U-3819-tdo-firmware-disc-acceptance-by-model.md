---
system: tdo
component: "Firmware acceptance"
question: "Which retail firmware images check the Portfolio version, video standard or region of a disc, and what do they do on failure?"
impact: low
impact_note: "needed only for open firmware rows other than FZ-1 USA"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3819 — PAL and per-model disc checks

- System — `tdo`
- Impact — low
- Source and contract — [3DO drive specification](../../crates/top-core/src/tdo/drive.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which retail firmware images check the Portfolio version, video standard or region of a disc, and what do they do on failure?

## Why it matters

An open PAL or Japanese row must decide whether to warn, refuse or start such a disc.

## What the references say

Drive note 11 mentions a PAL check on the OS version as a build choice and says that individual builds need correlation. U-1067 tracks stock acceptance of ordinary media.

## How it could be settled

Boot the same disc, identified by hash, on each catalogued firmware image and record the result.

## Current implementation choice

Stock firmware decides. The open firmware design covers FZ-1 USA only.
