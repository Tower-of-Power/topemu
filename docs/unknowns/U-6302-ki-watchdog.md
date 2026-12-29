---
system: arcade
component: "Killer Instinct Watchdog strap and reset domains"
question: "What drives the supervisor, what does JP32 disable, and which state survives each reset source?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6302 — Watchdog strap and reset domains

## Question

What drives the supervisor, what does JP32 disable, and which state survives each
reset source?

## Why it matters

A fictitious watchdog can reset a good diagnostic. Carrying a stale sound or kit
latch across reset can also change the next boot.

## What the references say

K 106,117–120,332–350,498–513 (single-source) describes a MAX705, link and reset
button without a confirmed service port, timeout or complete reset tree.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Inspect link continuity on unmodified boards. Scope WDI, WDO, reset, drive reset and
DSP reset during cold start, S3 and a deliberately stalled diagnostic. Check retained
latches after each event.

## Current implementation choice

No driver yet. Keep power, manual, sound and ATA reset distinct. Leave autonomous
watchdog expiry disabled in the provisional profile pending wiring evidence.
