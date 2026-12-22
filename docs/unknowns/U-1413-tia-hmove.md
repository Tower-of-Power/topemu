---
system: a2600
component: "TIA motion clocks"
question: "Which chip revisions lose a visible clock or miss a motion stop on a late HMxx write?"
impact: high
impact_note: late motion writes can shift objects or leave them moving on later lines
---
# U-1413 — TIA motion clocks

**Question** — Which chip revisions lose a visible clock or miss a motion stop on a late HMxx write?

**Why it matters** — The Cosmic Ark starfield and kernels hiding the left bar expose one-clock errors.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Atari \[2] excludes early rewrites from its recommended sequence (official). Stella \[7]\[14] offers phase and short-pulse variants. Gopher2600 \[25] reports missing clocks. O’Neil \[16] predicts a cycle-24 race (single-source, medium).

**How it could be settled** — Repeat the rewrite sweep with each object and HMCLR across h=0 and the blank exits. Log collision positions for four subsequent lines and compare warmed parts.

**Current implementation choice** — Follow §6, including a zero comparison after ordinal 15. Use normal phase and full h=0 delivery unless explicitly configured.
