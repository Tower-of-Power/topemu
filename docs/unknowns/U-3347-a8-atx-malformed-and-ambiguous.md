---
system: a8
component: "ATX files the layout does not settle"
question: "What should a reader do with a short record of another type, two sector data chunks or two sector lists in one track, or more than 65,535 sector copies?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "media module (issue #1826)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3347 — ATX files the layout does not settle

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — low — malformed images only
- Source keys and contract — ATX parser

## Question

What should a reader do with a record of another type shorter than the 32-byte
track header, with two sector data chunks or two sector lists in one track
record, with sector data offsets measured against a sector data chunk's header,
or with more than 65,535 sector copies in one image?

## Why it matters

A tool that writes unusual chunk layouts could produce an image we reject or
read differently. No image of the corpus is known to do so.

## What the references say

The media module header gives the layout and the typed errors and is silent on
these cases.

## How it could be settled

A research pass over the reference readers, or an image that shows the case.

## Current implementation choice

Every record shorter than 32 bytes is `BadRecordSize`; the data region of a
sector data chunk is its payload; the last data chunk and the last sector list
win; more than 65,535 copies is `TooLarge`.
