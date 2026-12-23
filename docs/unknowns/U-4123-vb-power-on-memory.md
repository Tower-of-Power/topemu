---
system: vb
component: "Power-on state"
question: "What do work RAM, VIP memory and the registers hold at power-on?"
impact: medium
impact_note: "titles that read before writing"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4123 — Power-on contents of memory and registers

**Question** — Work RAM needs a warm-up; its contents, the VIP memory and the register values at power-on are not documented.

**Why it matters** — A title that reads uninitialised memory behaves by chance on hardware and must behave deterministically here.

**What the references say** — Sacred Tech Scroll: 200 µs and eight dummy reads before WRAM use (doc-verified); no contents given.

**How it could be settled** — Dump memory from a cold console with a flash cartridge at the first instruction.

**Current implementation choice** — Zero fill, declared as a power-on profile so it can change without touching state layout.
