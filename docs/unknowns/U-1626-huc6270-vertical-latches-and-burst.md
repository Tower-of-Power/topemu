---
system: pce
component: "VDC vertical latches and burst entry"
question: "When do VPR, VDW, VCR, MWR and burst settings become effective around frame wrap, VSW, VDW and VCR?"
impact: high
impact_note: "mid-frame timing and DMA eligibility."
---
# U-1626 — VDC vertical latches and burst entry

## Question

When do VPR, VDW, VCR, MWR and burst settings become effective around frame wrap,
VSW, VDW and VCR?

## Why it matters

A one-phase difference changes display height, VRAM ownership and whether pending
DMA traverses active display.

## What the references say

The Hudson manual describes phase-local vertical field capture, MWR at vertical
blank, and burst taking effect next frame (official). Mesen2 captures the timing
fields and MWR geometry/width at VSW, with burst captured at VCE frame wrap
(single-source). Mednafen samples burst at VDW entry and treats zero-length phases
differently (single-source). Power-on storage and the consecutive interrupt
behavior when an extreme layout runs out of lines are unmeasured. [HuC6270 spec,
References][HuC6270 spec]

## How it could be settled

Change each high or low lane separately between frame wrap and VDW. Capture
display boundaries, IRQs and the completion time of VRAM writes. Repeat with VCR
zero and an overlong VDW. Record cold and warm reset separately.

## Current implementation choice

Use the VSW snapshot, external wrap burst latch, counter fallbacks and
deterministic initialization of quirks 2, 3 and 8 in the [HuC6270 spec].

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
