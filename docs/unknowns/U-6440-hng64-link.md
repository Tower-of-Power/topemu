---
system: arcade
component: "Hyper Neo Geo 64 KL5C80 and ARCNET"
question: "What timing and interrupt wiring connect the link CPU, FPGA, host mailboxes and ARCNET controller?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6440 — Hyper Neo Geo 64 KL5C80 and ARCNET

## Question

What timing and interrupt wiring connect the link CPU, FPGA, host mailboxes and ARCNET controller?

## Why it matters

Firmware checks local communication RAM even before a multiplayer session.

## What the references say

P 107–125, 136–140 reports a 10 MHz processor input. M 693–831 accelerates it, delays host polls and leaves the controller IRQ destination open.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Time the two mailbox directions, RAM grants, controller IRQ and token traffic on one cabinet, then two with distinct IDs. Compare link removal during startup and play.

## Current implementation choice

No driver yet. Run the link CPU on its own clock and test isolated cabinet startup first. Never force status or skip the network test.
