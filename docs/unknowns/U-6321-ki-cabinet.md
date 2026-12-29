---
system: arcade
component: "Killer Instinct Door, meter and DIP wiring"
question: "How do door interlock and meter outputs map to the ports, and does KI switch 1.6 affect every revision?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6321 — Door, meter and DIP wiring

## Question

How do door interlock and meter outputs map to the ports, and does KI switch 1.6
affect every revision?

## Why it matters

Service access, paid counts and the operator's settings can disagree with the
physical cabinet.

## What the references say

A pp. 11,14,37–38 and B pp. 16,19 (official) require an open door and mark bank one
switch six unused. K 498–502,572–688 (single-source) suggests meter bit zero, has two
candidate door bits and assigns KI a colour setting.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Run switch test with open and closed door and individually assert each contact. Trace
J3.6 and JAMMA J/8 for paid, free and service credits with both counter settings.
Compare switch 1.6 on each stock revision.

## Current implementation choice

No driver yet. Pass both raw DIP bytes. Retain output writes for observation and
expose service controls with an open door. Do not infer a meter count from every
write.
