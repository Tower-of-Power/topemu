---
system: pyuta
component: "CPU bus"
question: "How are CLKOUT, the video clock and READY phased at reset, and does MEMEN pulse for internal words?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q1](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5820 — Pyūta Jr. clock phase and reset strap

- **Question** — How are CLKOUT, the video clock and READY phased at reset, and does MEMEN pulse for internal words?
- **Why it matters** — Automatic waits affect every external byte. The relative clock phases also change which device sees a coincident edge.
- **What the references say** — TI [C, pp. 8–14, 29, 55] specifies division by four, internal cycles independent of READY and high at release for automatic waits (official). MAME [M2, M7] uses the opposite polarity with no automatic waits on Tomy (single-source). The crystal marking [J] does not establish phase.
- **How it could be settled** — CPU5 should capture RESET, CLKOUT, video input, READY, MEMEN and IAQ through vector acquisition and compare external and internal workspaces. Repeat with both straps on an isolated part.
- **Current implementation choice** — Use the nominal 10,738,635 Hz input and return low on release under the TI rule. Internal cycles do not select board devices. Absolute reset phase is left to the machine.
