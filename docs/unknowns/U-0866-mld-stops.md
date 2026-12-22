---
system: mld
component: "Stop precedence"
question: "Which picture and field remain visible, and which comparator survives a simultaneous stop?"
impact: high
impact_note: a missed stop can skip an input window
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0866 — Mega LD Stop precedence

- System — `mld`
- Impact — high
- Source keys and contract — [ld-drive](../../crates/top-core/src/mld/transport.rs) and P0

## Question

Which picture and field remain visible, and which comparator survives a
simultaneous stop?

## Why it matters

A missed or duplicated stop changes a branching game’s input window.

## What the references say

R:2525–2572,2679–2798 and D:152–164 (single-source, ares) run eligible CAV VBI
before ABA equality. VBI can disarm a programmed stop while leaving its bytes
visible. The author questions both that clearing and the field to retain. The
hardware result is `unknown`.

## How it could be settled

Place marked stops on A alone, B alone and both. Arrange programmed equality and
repeat on the same ABA. Compare adjacent fields, O06/O07/O09 and O1A–1F through
hold, blank, still, step, I0C.7 before and after the hit, trigger and resume.

## Current implementation choice

Follow the pin’s event order, including skip and latch eligibility. Keep host
presentation suppression independent of guest blanking. R1 is a spec only. No
hack added.
