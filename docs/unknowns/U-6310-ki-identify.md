---
system: arcade
component: "Killer Instinct Factory ATA identification"
question: "What IDENTIFY fields are returned by each factory drive and which fields do the stock U98 revisions consume?"
impact: high
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6310 — Factory ATA identification

## Question

What IDENTIFY fields are returned by each factory drive and which fields do the stock
U98 revisions consume?

## Why it matters

The labeled KI2 drive differs from the string simulated by the reference. A guessed
identity can hide a media mismatch.

## What the references say

K 121–127,332–346,842–850 (single-source) reports two different drive labels and
supplies the same designation in different fields. H atastorage.cpp:873–903
(single-source) can obtain a separate identity page from image metadata.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Compare factory drive and preserved metadata identities by digest. Record field
positions read, geometry and diagnostic outcome for each matched stock pair. Retain
no serial payload, firmware or disk bytes in the project.

## Current implementation choice

No driver yet. Prefer validated original metadata or a matching external identity.
Keep a missing identity explicit. Do not fabricate a successful response or silently
select modified firmware.
