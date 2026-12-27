---
system: zeebo
component: "Application processor"
question: "Which intervening stores and exception entries clear the local exclusive monitor on the Zeebo's ARM11?"
impact: low
impact_note: "changes whether a guest atomic update must retry"
filed_from: "[Local monitor](../../crates/top-arm/src/v6/exclusive.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5405 — ARM11 local exclusive monitor

- **Question** — Does a normal store to the reserved word or a neighbouring word clear the local reservation? Does it survive exception entry?
- **Why it matters** — An extra failure of `STREX` changes the number of retries and the cost of the sequence.
- **What the references say** — ARM DDI 0100I, A2 and A4, defines the exclusive pair. ARM DDI 0406C, A3.4, describes the implementation choices for the local monitor (official). The [hardware note](../research/zeebo/README.md) does not identify the core revision or give monitor measurements (U-5401).
- **How it could be settled** — On a development console, insert a byte, halfword or word store at successive offsets between a word pair. Compare the returned status with a control pair. Use a minimal handler with no stores to test exception entry separately.
- **Current implementation choice** — Model 1 reserves exactly one aligned word. An ordinary write touching that word or entry to an exception clears the reservation. A write to another word leaves it alone. The machine can explicitly clear the reservation across a context switch.
