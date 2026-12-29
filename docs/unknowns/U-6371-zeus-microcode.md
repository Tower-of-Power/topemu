---
system: arcade
component: "Midway Zeus — Zeus II uploaded programs"
question: "How do uploaded instructions select packet size, mesh state, frame transfers, lights and bias?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6371 — Zeus II uploaded programs

## Question

How do uploaded instructions select packet size, mesh state, frame transfers,
lights and bias?

## Why it matters

A valid relocated program must parse its list and advance to the next packet
correctly.

## What the references say

Z 622–744,1033–1046,1294–1328,1450–1542 selects behaviour from upload source
and cabinet. It does not specify instruction execution.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Run equivalent synthetic uploads at two addresses. Independently change
length, destination and a single control field. Observe consumption and final
register markers without publishing program data.

## Current implementation choice

No Zeus driver yet. Preserve upload contents and execution position in machine
state. Exclude source-address and game dispatch from the model.
