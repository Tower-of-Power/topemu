# U-1652 — Identifying Populous and Tennokoe Bank cards from a dump

## Question

Which length and SHA-1, or other property of the image, identifies the Populous
and Tennokoe Bank cards, and which TurboGrafx-16 dumps are known to be stored
bit-reversed?

## Why it matters

A `HuCard` has no header. Without card RAM Populous cannot keep its data, and
Tennokoe Bank cannot store saves. A bit-reversed dump loaded as stored does not
boot.

## What the references say

The board spec (`crates/top-core/src/pce/board.rs`, items 5, 8 and 14) gives the
wiring of both cards and requires a known hash or an explicit choice for the bit
order. It gives no card hash. Confidence: none for identification. The firmware
pool holds boot cards only.

## How it could be settled

A redistributable hash list whose licence the clean-room rules accept, or hashes
computed by a maintainer from the media.

## Current implementation choice

Only the 2560 KiB length selects a mapper by itself. Populous and Tennokoe Bank
need `MapperChoice`. Bit order comes from the boot-card table in
`crates/top-cart/src/pce/image.rs` or the user's choice, with a reset-vector
suggestion that is never applied on its own.
