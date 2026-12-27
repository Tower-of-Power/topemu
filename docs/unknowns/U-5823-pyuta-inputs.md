---
system: pyuta
component: "Panel and paired controllers"
question: "What are the handset polarities, button order, isolation and serial aliases on the Jr.?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q4](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5823 — Pyūta Jr. contacts and CRU sense

- **Question** — What are the handset polarities, button order, isolation and serial aliases on the Jr.?
- **Why it matters** — A swapped fire button or missing second player can prevent game selection. Incorrect aliases can activate unrelated panel functions.
- **What the references say** — Tomy [J, manual p. 15] shows the paired plug (official). The Tutor pinout [T] is for another board. ePyuTa and MiSTer [E1, F3] describe both outer rows, which MAME [M4] leaves empty. MAME retains the computer CRU handler [M3] (single-source per model).
- **How it could be settled** — INPUT1 should sample all four byte addresses and serial bits 7600–763F with the plug removed, then test each contact, both fires, diagonals and both players together. Measure CRUIN when no device drives it.
- **Current implementation choice** — Use four independent active-high rows with SL and SR in masks 04 and 08. Keep both colour selectors separate. No keyboard aliases are decoded and external CRUIN defaults to zero.
