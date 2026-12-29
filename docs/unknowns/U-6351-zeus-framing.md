---
system: arcade
component: "Midway Zeus — Zeus 1 command modes"
question: "Which state selects FIFO 25 length, short clears and the effects of pointer or synchronization packets?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6351 — Zeus 1 command modes

## Question

Which state selects FIFO 25 length, short clears and the effects of pointer or
synchronization packets?

## Why it matters

Losing one word changes the interpretation of every later command.

## What the references say

V 442–495,749–953,967–1050 distinguishes an early program by name,
approximates a clear and leaves several pointer targets and 2D/70 unresolved.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Vary one setup write before a synthetic direct packet. Follow it with a
register marker and read colour, depth and cursor. Relocate a table unchanged,
then vary its contents.

## Current implementation choice

No Zeus driver yet. Use established forms with explicit stream context.
Preserve unresolved packets for diagnosis without title checks.
