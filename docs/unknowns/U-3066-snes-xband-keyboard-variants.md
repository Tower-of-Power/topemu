---
system: snes
component: "XBAND keyboard variants"
question: "Which alternate, unused or regional keys and layouts are confirmed on physical keyboards?"
impact: medium
impact_note: "complete layout and Japanese client input"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3066 — Which physical keys and regions use the documented XBAND scancodes?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — medium — complete layout and Japanese client input.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  PS/2 set-2-like byte stream and official key descriptions. Keep the evidenced make/break examples.

## Question

What do unused physical keys, alternate controller buttons and both Shift keys emit, and are there any keyboard revisions or Japan-specific text behavior?

## Why it matters

The controller/navigation keys and the mail/chat character input can diverge between devices and client revisions.

## What the references say

The manual (official) describes controller-equivalent and text-navigation keys, with some reserved keys. Fullsnes (single-source, nocash) lists known codes and alternate assignments, with uncertain physical assignments. Its Japanese emulation observation distinguishes recognized cursor/Enter navigation from ignored typed characters.

## How it could be settled

Collect repeated raw packets for each physical key on available keyboard revisions, including simultaneous modifiers, releases and special buttons. Re-run in the USA and Japanese firmware UI with verified images and compare delivered raw packets, navigation and visible text.

## Current implementation choice

Stage 1 only. Limit asserted scancodes to the evidenced examples and byte framing. Leave unknown keys and Japan-specific layout unset.
