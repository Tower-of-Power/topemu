---
system: a8
component: "RAM expansions"
question: "Does the XEGS game appear when an expansion suppresses BASIC while b1 and b6 are low?"
impact: low
impact_note: "expanded XEGS only"
filed_from: "[decode tables](../../crates/top-a8/src/expansion.rs) (issue #1834)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3305 — XEGS game window while an expansion suppresses BASIC

**Question** — In the 576 and 1088 KiB profiles, b1 selects a bank and BASIC
is suppressed while the window is extended. With b1 and b6 both low, does
`$A000-BFFF` show the built-in game or RAM?

**Why it matters** — Code on an expanded XEGS reads different bytes in the
window.

**What the references say** — The
[board specification](../../crates/top-machine-a8/src/lib.rs) says the game
follows b6 whenever BASIC is off, and that ROM suppression is applied before
the priority check. It does not state whether a suppressed BASIC counts as off.

**How it could be settled** — A specification pass over the reference
behaviour, or a test program on an expanded XEGS.

**Current implementation choice** — A suppressed BASIC is off, so b6 low
shows the game.
