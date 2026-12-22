---
system: lynx
component: "Suzy math status and timing"
question: "When do result bytes and status become visible, and which partial accesses, divisor cases or overflows change the hardware computation?"
impact: high
impact_note: "Math warning, result publication and timing hazards"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2248 — Math warning, result publication and timing hazards

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

When do result bytes and status become visible, and which partial accesses, divisor cases or overflows change the hardware computation?

## Why it matters

Polling latency, IRQ use and intermediate register reads can disagree even when ordinary arithmetic is correct.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy.cpp:338–430 and src/suzy_inline.h:445–531,3384–3414) publishes at trigger, uses 44/54 and 176+14×CLZ16 ticks and sets UNSAFE. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyMath.cpp:84–157) has different warning/carry logic. Holani (7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338, src/suzy/math.rs:25–159) publishes at completion. The period manual warns of bad remainder cases, and the release source flags $FFFF/$FF (b583dc43d532d3c41563a6fa35420614fbcead89, math/tests.s:477–548).

## How it could be settled

Phase-sweep reads, partial writes and retriggers from before command through busy clear. Test $0000/$8000 sign, $00FF and zero divisors, nonzero remainders and accumulation with opposing sign and carry outcomes.

## Current implementation choice

Use Gearlynx's early publication and countdown, sign latches, mathematical remainder and unsigned accumulator carry. Keep exact silicon corruption and status publication unresolved.
