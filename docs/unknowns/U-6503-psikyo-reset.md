---
system: arcade
component: "Psikyo watchdog and reset scope"
question: "Which access feeds the 3771 on each board, how long is its timeout and what resets with the CPU?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6503 — Psikyo watchdog and reset scope

## Question

Which access feeds the 3771 on each board, how long is its timeout and what resets with
the CPU?

## Why it matters

A stuck cabinet might never recover or a healthy one might reset during service.

## What the references say

Single-source. S:156,222,285,544,566,856 models a feed on PS3 alone. D:88,106,268–291
shows the PS4 supervisor without a corresponding feed. The SH7604 has its own watchdog
(official H §12, see T:37–45,214–216).

Media observation from the [address-space study](../research/psikyo-sh2/README.md#on-chip-boundary).
On eight available sets the manual vector pair falls outside the program and stack
classes of the power-on pair. This distinguishes the two reset paths but does not
show which one the supervisor uses [H §4, T:52–59, official CPU behaviour].

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Trace supervisor input and reset outputs during cold start and during a synthetic stalled
loop. Suppress candidate reads individually. Check video, sound and EEPROM continuity on
recovery.

## Current implementation choice

`crates/top-arcade-psikyo-sh2` connects the reset button to the CPU alone. Video, EEPROM and
interrupt requests keep their state. On PS3-V1 the reads that feed the supervisor are only
counted, and it never expires. On PS5 no access feeds one. The watchdog of the CPU is
separate and works.
