---
system: arcade
component: "CPS-2 Cabinet panels"
question: "When are dial direction and count sampled, and which alternate lockouts or mahjong controls are physically wired?"
impact: medium
impact_note: "Rotary aim, credits and cabinet bindings"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5670 — CPS-2 Cabinet panels

## Question

When are dial direction and count sampled, and which alternate lockouts or mahjong controls
are physically wired?

## Why it matters

A stale direction bit reverses a spinner at wrap. A guessed keyboard can hide usable
joystick controls.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 1170–1194, 1258–1329, 1656–1671, 1717–1742, 1784–1800, 12813, 12842] assigns one-player
sticks and reverses lockout for `mmatrix`. [J 240–249, 283–291] agrees on selector routing.
It does not establish original switch timing or a keyboard matrix.

## How it could be settled

Check operator harness diagrams and trace the selector around slow rotation, rest, reversal
and wrap. Check coin inhibit at both levels and correlate each panel contact with
service-mode input.

## Current implementation choice

Use the documented joystick profiles and the §4 selector. No encoder is connected: the
spinner cabinets report that they have none, and the paddle cabinets read two counts at
rest. `mmatrix` uses the reversed lockout of the reference. An encoder would add its last
sampled direction and count to the saved state.
