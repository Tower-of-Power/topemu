---
system: cdi
component: "CDIC"
question: "How long do a seek and a disc spin-up take before the first sector arrives, and how does the time depend on the distance?"
impact: medium
impact_note: "loading times, and software that expects the first sector neither too early nor too late"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4643 — CDIC seek and spin-up time

## Question

How long do a seek and a disc spin-up take before the first sector arrives, and how does the time
depend on the distance?

## Why it matters

A program starts a read and waits for the first sector interrupt. If the sector comes too soon the
program may not be ready, and it hangs; if it comes too late, sound and picture that were timed
against the drive fall apart.

## What the references say

No official timing was found. MAME at commit `6d6de13e5f38`, `src/mame/philips/cdicdic.cpp:1280`,
waits six sector periods after every read or seek command, whatever the distance, and its comment
says that fewer lock some software up (reference behaviour, one witness). A write-up of another
emulator reports 20 sectors, \[E2] of the research note.

## Current behaviour

`top-cdic` does not wait by itself: the family decides when the first sector of a read arrives.

## How to resolve

Time the first data interrupt after a seek on a real player for short, middle and long distances.
Until then six sector periods at 75 Hz is the contract for the family crate.
