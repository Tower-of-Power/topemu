---
system: arcade
component: "CXD8661R clocks"
question: "Which CPU, timer, draw and DMA rates follow the 100 MHz input on COH-700 and ZN-2?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5980 — CXD8661R clocks

- **Question** — Which CPU, timer, draw and DMA rates follow the 100 MHz input on COH-700 and ZN-2?
- **Why it matters** — Busy loops, interrupt phase and GPU backpressure depend on different clocks.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. S 850–877,1118–1168 and Z 92–123,419–469 show the oscillator and a half-rate GPU device clock. C uses a four-input-clock instruction budget even for retail.
- **How it could be settled** — Time an unrolled cached loop, timer 2 and a fixed fill between horizontal edges, then repeat with DMA traffic on both boards. Compare oscillator counts directly.
- **Current implementation choice** — No driver yet. Use 50 MHz for provisional system comparisons and the separate video reference. Keep draw throughput independently configurable.
