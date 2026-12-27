---
system: zeebo
component: "Application processor"
question: "Does the system set the ARM1136 auxiliary control bit RV before a BREW applet starts?"
impact: medium
impact_note: "decides whether user-mode cache range operations execute or trap"
filed_from: "[ARM1136 user CP15](../../crates/top-arm/src/v6/cp15.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5406 — ARM1136 cache range access

- **Question** — Does the system leave range operations enabled for an applet?
- **Why it matters** — A library using a range clean or prefetch may take an undefined instruction exception.
- **What the references say** — Arm DDI 0211K, table 3-47 and figure 3-36 (official, high confidence), gives RV a reset value of zero. Setting it disables the block transfers. Table 3-78 identifies the three operations available to User mode. The [hardware note](../research/zeebo/README.md) gives no value for RV after system startup.
- **How it could be settled** — On a development console, run a probe applet that prefetches a mapped data range with `MCRR p15,2` and records whether it reaches the next instruction. Compare with a data memory barrier as a control.
- **Current implementation choice** — The machine's CP15 register file defaults to RV clear. With RV set it refuses all three user range transfers. The instruction-cost model has no background prefetch, so block transfer status reports idle.
