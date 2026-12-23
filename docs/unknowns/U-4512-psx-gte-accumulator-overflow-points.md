---
system: psx
component: "GTE accumulators"
question: "Inside a GTE command, after which additions is the 44-bit overflow test applied, and do later steps see the wrapped 44-bit sum, the stored 32-bit register or the full value?"
impact: medium
impact_note: "results and flags for out-of-range operands"
filed_from: "[GTE specification](../../crates/top-gte/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4512 — GTE accumulator overflow points

- **Question** — After which additions is the 44-bit overflow test applied, and do later steps of the same command see the wrapped 44-bit sum, the stored 32-bit register or the full value?
- **Why it matters** — For operands in the normal range all three readings agree. They differ for large translations and far colours, which hardware test programs use.
- **What the references say** — The community hardware specification defines the flags as "result larger than 43 bits" and gives each command as a formula over the registers (`doc (psx-spx)`). It does not state the order of the tests or the width carried between steps. For the screen coordinates it writes the result as MAC0 divided by `0x10000`, which read literally uses the 32-bit register.
- **How it could be settled** — The published fuzz tests with hardware results, restricted to operands that overflow one partial sum at a time.
- **Current implementation choice** — The test runs after every addition of a matrix row and the wrapped sum is carried on. IR1–IR3 saturate from the stored 32-bit accumulator. The screen coordinates, IR0, OTZ and the depth-cue difference saturate from the value before it is cut to 32 bits.
