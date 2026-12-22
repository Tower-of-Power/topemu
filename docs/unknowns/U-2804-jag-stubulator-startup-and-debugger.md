---
system: jaguar
component: "Development board firmware"
question: "Which visible reset-to-ready states and ordinary Alpine host responses differ across stock Stubulator revisions?"
impact: low
impact_note: "development profile compatibility."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2804 — Stubulator startup and debugger revisions

- System — `jaguar`
- Impact — low
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

Which visible reset-to-ready states and ordinary Alpine host responses differ across stock
Stubulator revisions?

## Why it matters

This affects development profile compatibility.

## What the references say

[Alpine Development
System](https://www.jagware.org/jag_uploads/dev/glenn_bruner_atarishowroom/alpine.htm)
describes the Stubulator role (single-source). The board specification records revision
differences as open.

## How it could be settled

Compare cold startup and documented debugger commands on each stock development ROM. Start
with reference captures and manuals.

## Current implementation choice

Expose the selected stock development ROM through the board's development profile and let it
determine the visible responses.
