---
system: arcade
component: "M52 family DIP switches without a known function"
question: "What do the undocumented switches do, and how is the analogue accelerator of Tropical Angel read?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6595 — M52 family DIP switches without a known function

## Question

What do the undocumented switches do, and how is the analogue accelerator of Tropical Angel read?

## Why it matters

Operator settings only.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] (single-source) marks switches of Shot Rider and of several DSW2 banks as unknown. `m57.cpp:473` says that the accelerator is read at D003, which is also the first DIP bank, so something must select between them.

## How it could be settled

Operator manuals, or a trace of each switch in the program.

## Current implementation choice

Expose the raw switches without a claim. Leave the accelerator option off.
