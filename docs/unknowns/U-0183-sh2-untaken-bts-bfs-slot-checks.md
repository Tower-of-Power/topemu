---
system: 32x
component: "SH-2 delay slots"
question: "Does an untaken BT/S or BF/S still form a delay slot for slot-illegal and interrupt checks?"
impact: medium
impact_note: "not-taken delayed conditional branches"
---
# U-0183 — Untaken BT/S and BF/S delay-slot checks

- System: `32x`
- Component: SH-2 delay slots
- Impact: **medium** — interrupt latency and slot-illegal entry on the not-taken path of BT/S and BF/S
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When BT/S or BF/S is not taken, is the following instruction still a delay slot for slot-illegal detection, interrupt deferral and address-error deferral, or do those checks apply only when the branch is taken?

## Why it matters

[U-0028](U-0028-sh2-interrupt-acceptance-in-delay-slot.md) is settled for a real delay slot: H §4.6.1 says the delayed branch and the following instruction execute consecutively, and neither an address error nor an interrupt is accepted between them. BT/S and BF/S are in the slot-illegal set (H table 4.9) when they themselves sit in a slot. Their own operation listings call `Delay_Slot` only when the condition is taken, and otherwise just advance PC by 2. A core that always treats the successor as a slot will defer an interrupt and will take vector 6 for a branch in that successor even when T does not match. A core that follows the listing will not.

## What the references say

- **Hitachi SH7604 hardware manual, §4.6.1 and table 4.10** — deferral across a delayed branch is stated without a condition on T (`official` for an instruction that is a delayed branch).
- **Hitachi SH7604 hardware manual, table 4.9** — BT, BF, BT/S and BF/S are slot-illegal when they occupy a delay slot (`official`).
- **Hitachi SH-1/SH-2 programming manual, BF/S and BT/S operation listings** — `Delay_Slot` is inside the taken arm (`official` as the listing). The listing and §4.6.1 are not the same sentence.
- **Programming manual, table 5.7** — not-taken BT/S and BF/S issue in one state, the same as an untaken BT/BF, which has no slot (`official` for the issue count; it does not by itself say whether the one state still pairs with the successor).

## How it could be settled

Put a branch, and separately an undefined opcode, in the successor of BT/S and of BF/S. Sweep a 32X interrupt across that pair. Compare vector, saved PC and acceptance latency for both values of T. The taken arm is the control: it must match §4.6.1.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/isa.rs` (`IsaHypotheses::untaken_slot`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
