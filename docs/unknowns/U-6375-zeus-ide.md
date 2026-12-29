---
system: arcade
component: "Midway Zeus — Zeus II auxiliary storage"
question: "Does any surveyed Zeus II revision route an operational ATA interface beyond the configuration register?"
impact: medium
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6375 — Zeus II auxiliary storage

## Question

Does any surveyed Zeus II revision route an operational ATA interface beyond
the configuration register?

## Why it matters

Requiring a disk would exclude ROM cabinets. An attached controller could
still affect diagnostics.

## What the references say

E pp. 8,47 and G p. 3 mention hard disks in cautions. B 369–448 names an IDE
control, while B 877–895,1717–1746,1935–1958 shows ROM windows and no task
file or disk declaration.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Inspect connector population, schematics and chip selects during startup for
each revision. Look for actual ATA register cycles and an interrupt route.

## Current implementation choice

No Zeus driver yet. Use the documented ROM populations. Add no disk or ATA
response without attachment evidence.
