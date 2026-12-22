---
system: mld
component: "Player link and polling"
question: "When do status, packet errors and interrupts become visible relative to a PAC command?"
impact: high
impact_note: busy polling can stall boot
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0861 — Mega LD Player link and polling

- System — `mld`
- Impact — high
- Source keys and contract — [pac-bridge](../../crates/top-core/src/mld/bridge.rs) and P0

## Question

When do status, packet errors and interrupts become visible relative to a PAC
command?

## Why it matters

Boot firmware can miss busy completely or wait indefinitely if report
publication depends on the wrong clock.

## What the references say

Pioneer ARP2757 p. 99 figs. 8-14/15 (official) shows XIRQ and two ten-nibble
transfers including the preceding reply. R:185–208,233–249,340–352,589–620
(single-source, ares) models live output echoes and mechanism transitions by
read counts. No verified packet-to-register map follows. The hardware result is
`unknown`.

## How it could be settled

Correlate XIRQ, DBUS, CDCK and HOCK with Sub strobes and IRQ levels. Repeat
idle, LD and CD commands at three polling rates including no reads. Alternate
live reads with snapshot edges and vary one input bit per exchange to locate
checksums and status lag.

## Current implementation choice

Use the pin’s five-read echo and ten busy evaluations. Keep them distinct from
CDD service and physical link intervals. R1 is a spec only. No hack added.
