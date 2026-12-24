---
system: marty
component: "CPU"
question: "What does the 80386SX do with the encodings that the manual leaves blank?"
impact: medium
impact_note: "a wrong choice changes an exception into an operation, or the reverse"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4720 — blank encodings of the 80386

**Question** — What does the 80386SX do with the encodings that the manual leaves blank?

**Why it matters** — A program that uses one, on purpose or in a detection routine, sees an exception where the processor performs an operation, or the reverse.

**What the references say** — The opcode map leaves `82h`, `D6h`, `F1h` and many `0Fh` cells blank, and the group tables leave `/6` of the shifts and `/1` of `F6h`/`F7h` blank. The manual does not say which blank cells raise exception 6. It also does not say what a mode field other than 11 does in `MOV` with special registers, or whether an undefined opcode wins over a fetch fault in its later bytes.

**How it could be settled** — The `SingleStepTests/80386` vectors cover part of the map. The rest needs a test on the processor with a published log.

**Current implementation choice** — Every blank encoding raises exception 6. The mode field is ignored in `MOV` with special registers. An undefined opcode is reported before later bytes are read.
