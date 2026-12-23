---
system: tdo
component: "Firmware acceptance"
question: "Which retail firmware images were built with the option that rejects discs with system version 0, and does any retail image check a region?"
impact: low
impact_note: "needed only for open firmware rows other than FZ-1 USA"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3819 — PAL and per-model disc checks

- System — `tdo`
- Impact — low
- Source and contract — [3DO drive specification](../../crates/top-machine-tdo/src/drive.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which retail firmware images were built with the option that rejects discs with system version 0, and does any retail image check a region?

## Why it matters

An open PAL or Japanese row must decide whether to warn, refuse or start such a disc.

## What the references say

§9 of the [boot specification](../specs/3do-open-firmware-boot.md) (`official (vendor source)`): a build option for PAL ejects a disc whose operating system record has version 0. No region check exists in the archive for any variant. The archive does not say which retail images used the option. U-1067 tracks stock acceptance of ordinary media.

## How it could be settled

Boot the same disc, identified by hash, on each catalogued firmware image and record the result.

## Current implementation choice

Stock firmware decides. The open firmware design covers FZ-1 USA only.
