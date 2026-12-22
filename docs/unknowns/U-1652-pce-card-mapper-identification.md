---
system: pce
component: "HuCard identification"
question: "Which hashes identify Tennokoe Bank and any other Populous pressing?"
impact: medium
---
# U-1652 — Identifying Populous and Tennokoe Bank cards from a dump

## Question

Which length and SHA-1, or other property of the image, identifies the
Tennokoe Bank card, and are there other pressings of Populous?

## Why it matters

A `HuCard` has no header. Without card RAM Populous cannot keep its data, and
Tennokoe Bank cannot store saves.

## What the references say

The board spec (`crates/top-core/src/pce/board.rs`, items 8 and 14) gives the
wiring of both cards and no card hash. Populous is identified by its 512 KiB
headerless CPU-order image, SHA-1
`4912ccc31bdd45ef9483ea345bbe4c4ff2d70779` (#519). Confidence: high for that
image, none for Tennokoe Bank.

## How it could be settled

A redistributable hash list whose licence the clean-room rules accept, or hashes
computed by a maintainer from the media.

## Current implementation choice

The 2560 KiB length selects SF2 and the SHA-1 above, taken before patching,
selects Populous. Tennokoe Bank needs `MapperChoice`. Bit order is no longer
part of this question: board spec item 5 resolves it from the image.
