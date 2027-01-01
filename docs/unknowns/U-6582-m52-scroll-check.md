---
system: arcade
component: "M52 read-back of the scroll register"
question: "What circuit answers reads at 8800–8fff, and for which scroll values does a game check it?"
impact: medium
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6582 — M52 read-back of the scroll register

## Question

What circuit answers reads at 8800–8fff, and for which scroll values does a game check it?

## Why it matters

A wrong value can stop Moon Patrol.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m52.cpp:396` (single-source) returns the count of ones in bits 0–6 of the first strip's X register, exclusive-or bit 7.

## How it could be settled

Sweep the register on a board and read every value back.

## Current implementation choice

Follow [1] for all 256 values.
