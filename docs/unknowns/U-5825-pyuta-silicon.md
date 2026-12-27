---
system: pyuta
component: "TMS9995"
question: "Which CPU revision is fitted, and how does it handle overflow, byte timer writes and coincident requests?"
impact: medium
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q6](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5825 — Pyūta Jr. CPU mask and interrupt timing

- **Question** — Which CPU revision is fitted, and how does it handle overflow, byte timer writes and coincident requests?
- **Why it matters** — These details affect multiply timing, live timer values and the interrupt vector taken by diagnostic programs.
- **What the references say** — The pictured part [J] is a TMS9995NL (single-source). TI [C, pp. 13–20, 47–53] documents the overflow erratum and separate multiply timings but leaves a partial reload unspecified. MAME [M7] duplicates the byte (single-source).
- **How it could be settled** — CPU5 should record the mask marking and compare multiply traces, both decrementer byte lanes, FLAG0/1 changes and concurrent interrupts. Check the saved status and vector on each run.
- **Current implementation choice** — Retain the shared CPU defaults of later multiply timing, disabled overflow trapping and duplicated decrementer bytes. Board decode excludes both timer bytes.
