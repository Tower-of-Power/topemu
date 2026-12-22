---
system: lynx
component: "Power and backlight"
question: "How do power hold, inactivity cutoff and the backlight interact by board and supply?"
impact: medium
impact_note: power events and replay across reset
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2269 — Power latch, inactivity timeout and backlight revisions

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

How do the physical OFF/ON buttons, SYSCTL1 power hold, inactivity timeout and Lynx II backlight switch interact on each retail PCB and supply type?

## Why it matters

Power changes interrupt execution and durable writes. A backlight control can affect what the player sees while software keeps running.

## What the references say

Atari's Lynx I owner manual gives different inactivity timeouts on batteries and adaptor. The Lynx II manual and erratum document the backlight switch and removal of automatic switch-off. The drawings show board power control and the II backlight circuit. Epyx specifies SYSCTL1.1 as the power bit. Gearlynx stops frame execution when the power bit reports off (`src/mikey_inline.h:286–298`, `src/gearlynx_core.cpp:239–244`, pin 29d44b8), without qualifying a physical inactivity/power latch delay.

## How it could be settled

Observe POWERCOM, reset and the LCD light while executing a marker loop and varying the power bit, supply, controls and idle duration. Confirm whether software execution and LCD data continue while the backlight is off.

## Current implementation choice

Use explicit power events and the SYSCTL1 hold bit as in the specification. A new power-on performs the seeded cold start. Treat the Lynx II backlight switch as presentation. No timed inactivity shutdown is inferred from the reference.
