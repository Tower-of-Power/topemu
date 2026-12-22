---
system: jag
component: controller ports
question: "Do lines glitch during insertion or removal, and does any program depend on it?"
impact: low
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2876 — Reads while a controller is inserted or removed

- System — `jag`
- Impact — low
- Source keys and contract — [port specification](../../crates/top-core/src/jag/ports.rs), S-JAG-IO #571, M-JAG epic #523

## Question

Do lines glitch during insertion or removal, and does any program depend on it?

## Why it matters

Only a program that polls during a plug change could observe it.

## What the references say

Neither Virtual Jaguar nor MAME models a transient. Pins and line citations are in the specification.

## How it could be settled

Log port reads at a high rate on a console while plugging devices.

## Current implementation choice

No transient: the new device is visible at the next input boundary.
