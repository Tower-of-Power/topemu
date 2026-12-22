---
system: gba
component: "Keypad compare"
question: "Does AND permit extra keys or a zero mask, and does IF retrigger without a change in key condition?"
impact: medium
impact_note: "HALT/STOP callers can wake or wait forever for a button combination."
---
# U-2623 — Keypad compare

**Question.** Does AND permit extra keys or a zero mask, and does IF retrigger without a
change in key condition?

**Why it matters.** HALT/STOP callers can wake or wait forever for a button combination.

**What the references say.** GBATEK describes matching all selected keys. NanoBoyAdvance
compares the entire pressed set and evaluates on input events and control writes. See the
[irq header](../../crates/top-core/src/gba/irq.rs) for pinned line citations and the
confidence of the baseline.

**How it could be settled.** Use a programmable button fixture to press extra keys, clear IF
on a held match and rewrite KEYCNT with unchanged and partial masks.

**Current implementation choice.** Use reference equality for AND and reevaluate on input
and writes.
