---
system: md
component: "SVP SSP1601 flags"
question: "What are the L/OV equations, OP saturation versus suppression (AL), MACS/MOD flag effects and the unknown condition selectors?"
impact: medium
impact_note: "N/Z settled, the rest open"
---
# U-0191 — SSP1601 flag and condition truth tables

- System: `md`
- Component: SVP (SSP1601 core)
- Impact: **medium** — N/Z are settled; L/OV/OP matter only to non-retail code
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact L (carry/borrow) and OV equations for each ALU, MOD and MAC operation? With OP set, does an overflowing operation saturate the full 32-bit A or leave A unchanged, and what happens on negative overflow? How do MACS and the MOD ops affect flags? What do condition 0 with F=1, the reserved selectors and selectors 8–F do? What is USR0's phase, and which ST bits can be written and read back?

## Why it matters

The spec can only state N/Z as `consensus`. An OP-set add that overflows gives `$7FFFFFFF` under saturation but keeps the old low word under suppression. The two differ in AL, so a core can be visibly wrong while matching HF's AH-only example.

## What the references say

- **HF** svpdev Condition-flags (`hw-measured` for the listed cases) — `0x7FFF + 0x0001 = 0x7FFF` with OP set, and OV still sets. The text says the operation "won't have effect". L is carry past `$FFFF`. MOD F set/reset actions were tested from ST = 0. IE reads as 0. USR0 toggles on every ST read. USR1 was never seen high. Conditions 0–7 were verified with F=0/1, with F=1/cond 0 "not totally verified".
- **A** ares@1875ec6 `algorithms.cpp`:1–88 — L = carry out of bit 31, signed OV. OP saturates ADD to `$7FFFFFFF` and SUB to `$80000000` whatever the overflow sign. Condition 0 with F=1 never passes. Conditions 2/3 test ST bits 5/6.
- **F** MegaDrive_MiSTer@1b3f21f `SSP160x.vhd`:402–434 — clears L/OV on every result. Only conditions 0, Z and N are implemented, and condition 0 always passes.
- **P/J** — implement N/Z only (P `ssp16.c`:251–354, J `ssp1601.rs`:313–391).

## How it could be settled

Use the probe runner from [U-0190](U-0190-md-svp-isa-edge-cases.md). For each operation, seed A (high and low words) and ST with both initial flag states, run one instruction, then read ST and the full A (AH and AL) back. Include `$7FFF0000 + $00010000` and `$80000000 - $00010000` with OP set. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- ADD sets L to the carry out of bit 31. SUB and CMP set L to the borrow. ADD, SUB and CMP set OV on signed overflow. Logical operations and MOD keep L and OV. MAC forms clear them (F). Tests: `u0191_l_and_ov_equations_for_add_sub_cmp_and_logic`, `mac_uses_previous_product_then_loads_x_y_with_both_modifiers_once`.
- OP set and ADD/SUB overflow: A is left unchanged, which is HF's "won't have effect" reading, and OV sets. `suppress_overflow = false` gives sign-directed saturation. Test: `u0191_op_overflow_suppresses_by_default_and_saturates_when_configured`.
- Condition 0 with F = 1: **always**, which is HF's tentative reading and F's model. R3h changed this from A's "never". `ConditionZero::Never` and `::Unresolved` are options. Test: `u0191_condition_zero_with_f1_follows_config`.
- Selector 1 is never taken. Selectors 8–F are unresolved. Selectors 2/3 test the caller-supplied USR0/USR1 levels, not ST5/ST6. Test: `conditions_selector_table`.
- ST bits 10/11 cannot be written and read back the input levels, and IE reads as 0. USR0's phase is whatever the caller supplies, since no toggle is modelled. Test: `u0191_st_write_masks_inputs_and_read_reports_ie_zero_with_pins`.
