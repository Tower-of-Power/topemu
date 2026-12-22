---
system: neogeo
component: "`.neo` container details"
question: "Which writers append bytes after the last region, what encoding do the name and manufacturer fields use, and are any header bytes after offset 94 used?"
impact: low
impact_note: "Strict length, ASCII display, reserved bytes ignored on read and written as zero"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2425 — `.neo` container details

- System — `neogeo`
- Impact — low
- Source keys and contract — neo_format.rs quirks 5, 7; S-NG-CART #840, M-NG epic

## Question

Which writers append bytes after the last region, what encoding do the name and manufacturer fields use, and are any header bytes after offset 94 used?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

Geolith does not check the file length and ignores the header past the manufacturer field. The public documentation of the format was not re-read. Other tools may write extra data or Shift-JIS names.

## How it could be settled

A sample of `.neo` files from the common writers, hashed (never committed) and compared against the header fields.

## Current implementation choice

Strict length, ASCII display, reserved bytes ignored on read and written as zero.
