---
system: arcade
component: "Hyper Neo Geo 64 MCU interrupt exchange"
question: "Which strobes latch exchange addresses and arbitrate simultaneous MCU and CPU access?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6432 — Hyper Neo Geo 64 MCU interrupt exchange

## Question

Which strobes latch exchange addresses and arbitrate simultaneous MCU and CPU access?

## Why it matters

A lost edge changes initialization and input polling.

## What the references say

P 445–447 reports unused dual-port interrupt pins. M 921–926, 1094–1108, 2480–2534 associates an external strobe and port 7 transitions with commands and replies.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Capture external interrupt 0, port 7, chip enables and main IRQ while moving a command write across a counter wrap and a simultaneous byte access.

## Current implementation choice

No driver yet. Test the external strobe and falling-edge response while keeping both port histories and the address counter.
