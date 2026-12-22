---
system: lynx
component: "Suzy Mikey/Suzy handshake"
question: "How do nonzero CPUSLEEP, ACK at completion, terminal first links and stop-on-skip interact with the sleep and done latches?"
impact: high
impact_note: "Sleep, permission, stop and completion latch edge cases"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2240 — Sleep, permission, stop and completion latch edge cases

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

How do nonzero CPUSLEEP, ACK at completion, terminal first links and stop-on-skip interact with the sleep and done latches?

## Why it matters

A lost wakeup or accidental restart can hang the caller or consume another sprite.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/mikey_inline.h:457–475,1641–1655 and src/suzy_inline.h:719–741,1486–1564,2255–2277) admits zero CPUSLEEP under busy/permission/no-IRQ/no-done conditions. The suite documents early wake and delayed permission (b583dc43d532d3c41563a6fa35420614fbcead89, sdoneack/tests.s:320–565).

## How it could be settled

Phase-sweep ACK, sleep and permission against empty-list, active-list, skipped-list, forced-stop and natural-completion edges. Observe CPU first fetch and status before and after each request.

## Current implementation choice

Use independent run, permission, CPU sleep and persistent done states. Use the Gearlynx admission predicate and immediate terminal-first-link completion.
