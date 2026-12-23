---
system: cdi
component: "MCD212 mixer"
question: "Is a plane weight of 63 exactly full scale (divide by 63) or 63/64 (divide by 64)?"
impact: low
impact_note: "one code value of brightness in fades and blends"
filed_from: "[MCD212 coding and mixing](../../crates/top-mcd212/src/coding.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4622 — Plane weight scale: 63 or 64 as full

## Question

Is a plane weight of 63 exactly full scale (divide by 63) or 63/64 (divide by 64)?

## Why it matters

Every fade and cross-fade uses the plane weights. The two readings differ by at most a few code
values per component, visible in frame hashes and in comparisons with a reference.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §8.5 writes the
weighting as `(C - 16) * W / 64 + 16` (official). *CD-i Full Functional Specification* (Green
Book), chapter V, §5.9 defines the weight so that 63 means a factor of exactly one (official).
The two documents disagree.

## Current behaviour

`coding::weigh` divides by 64 (`WEIGHT_SCALE`), following the chip datasheet.

## How to resolve

Capture the digital or analogue output of a player showing a full-white plane at weight 63, or
take the reference emulator's value as the contract.
