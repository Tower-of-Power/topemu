---
system: cdi
component: "System software and the M48T08 clock"
question: "Which years does the player's system software accept from the clock, and what century does it give them?"
impact: low
impact_note: "the date a player shows, and software that refuses or resets a clock it finds out of range"
filed_from: "[CD-i machine assembly](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4677 — System software: accepted years of the clock

## Question

Which years does the player's system software accept from the clock, and what century does it
give them?

## Why it matters

The clock has two year digits. A session that starts at the host's date gives it the years 26
and later. System software of the early nineties may read them as 1926, refuse them, or set the
clock back to a date of its own.

## What the references say

The timekeeper's datasheet gives the year cell a range of 00 to 99 and no century (official).
No description of what the system software does with it was found, and no system ROM has been
run on this machine.

## Current behaviour

The clock takes the year of the session modulo 100. Nothing corrects it for the software.

## How to resolve

Run a system ROM with the clock at 1999, 2000 and a present date, and read what its clock page
shows and what it writes to the clock cells.
