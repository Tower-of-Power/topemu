---
system: mld
component: "Gate reset and revisions"
question: "Which commands, RAM, gains, hold and handshake survive each reset or tray change on S1 and S10?"
impact: high
impact_note: "the Mega CD firmware handoff can stall"
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0863 — Mega LD Gate reset and revisions

- System — `mld`
- Impact — high
- Source keys and contract — [pac-bridge](../../crates/top-core/src/mld/bridge.rs) and P0

## Question

Which commands, RAM, gains, hold and handshake survive each reset or tray change
on S1 and S10?

## Why it matters

A retained trigger can strand the Mega CD firmware handoff. A retained mute or
held picture changes later play.

## What the references say

Sega Mega-CD Hardware Manual pp. 56–57 (official) gives the gate sequence. Pin
io-external.cpp:72–119, D:714–726 and R:3018–3083 (single-source, ares) reset
CDD then the bridge while preserving live I0C onward on gate reset. That does
not settle every independent latch. The hardware result is `unknown`.

## How it could be settled

Set distinct live and staged bytes, RAM markers, unequal levels and a held
picture. Interrupt a seek with Sub reset, forced gate reset, warm restart, eject
and cold power separately. Compare the first handshake, clock enable, status,
marker checksums, image and tone levels by board and firmware hash.

## Current implementation choice

Apply the documented reset sequence and the pin’s PAC effects. Do not
extrapolate it to all tray and warm-reset paths. R1 is a spec only. No hack
added.
