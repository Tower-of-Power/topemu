---
system: arcade
component: "NAOMI Satellite ARCNET"
question: "How does the 837-13785 board address stations and signal delivery, loss and rejoining to each role?"
impact: high
impact_note: "Satellite, live display and backup station startup"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5882 — NAOMI Satellite ARCNET

## Question

How does the 837-13785 board address stations and signal delivery, loss and
rejoining to each role?

## Why it matters

A display may start with one role missing while a backup station waits for a
valid reply. Optical-link assumptions would misdiagnose the failure.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 302–303,611–619,693–696] identifies the accessory and several station
roles. The optical interface in [L 61–78] is a different PCB.

## How it could be settled

Inventory controller markings and connector routing on a matched installation.
Capture station selection, startup order, service traffic lengths, interrupt
edges and recovery after disconnect with two and then three stations. Record
no game payloads.

## Current implementation choice

No NAOMI driver exists at filing. Declare roles and require the proper
interface. Leave physical delivery unqualified pending a register and timing
contract.
