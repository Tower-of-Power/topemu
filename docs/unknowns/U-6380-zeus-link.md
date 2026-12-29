---
system: arcade
component: "Midway Zeus — Zeus II IEEE 1394 transactions"
question: "How are link offsets, PHY reset, node assignment, packet scheduling and INT3 connected for each board?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6380 — Zeus II IEEE 1394 transactions

## Question

How are link offsets, PHY reset, node assignment, packet scheduling and INT3
connected for each board?

## Why it matters

Peer discovery can fail while local transmit-ready polling appears to work.

## What the references say

L pp. 1–3 corrects E p. 4 to FireWire and requires power cycling. G p. 7
chains cabinets. B 627–637,883–889,1501–1507 and F 60–99,132–270 expose a
partial controller and a gated interrupt.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Record cycle counters, reset and packet timing without payloads on one and two
cabinets, then remove a peer. Check offset stride, mask writes, assigned IDs
and master absence.

## Current implementation choice

No Zeus driver yet. Model disconnected local registers first. Require
timestamped peer tests before exposing link support.
