---
system: arcade
component: "NAOMI ELAN SDRAM control"
question: "Which reset values and writable fields appear at ELAN offsets 14 and 1C across revisions?"
impact: low
impact_note: "Diagnostic register reads and boot setup"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5872 — NAOMI ELAN SDRAM control

## Question

Which reset values and writable fields appear at ELAN offsets 14 and 1C across
revisions?

## Why it matters

Firmware can check the memory configuration during startup. Reading a
post-initialisation value at reset can conceal missing setup writes.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[E 207–215] gives 2029 and A7320961. [FE 121–125,191–196] gives 2029 and
87320961 and suggests a different refresh default.

## How it could be settled

Observe reset and first firmware reads and writes with a bus analyser, then
compare service-mode readback after cold and warm starts on identified
assemblies. Avoid altering live refresh settings.

## Current implementation choice

No NAOMI driver exists at filing. Use the values in [E] for initial comparison
and tag the board revision.
