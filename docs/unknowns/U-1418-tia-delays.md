---
system: a2600
component: "TIA register delays"
question: "Which chips delay PF, colour, score and player or ball transfers together?"
impact: medium
impact_note: "a one-clock delay can change which playfield cell or player copy updates"
---
# U-1418 — TIA register delays

**Question** — Which chips delay PF, colour, score and player or ball transfers together?

**Why it matters** — Split playfields and multiplexed sprites expose the first affected pixel.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Stella \[7]\[17] provides independent options but GRP1 uses a fixed ball transfer delay. Gopher2600 \[25] groups some delays differently (single-source each, medium).

**How it could be settled** — Stagger PF and colour writes around each cell edge and swap GRP1 around an ENABL edge. Record the first affected pixel and collision under every VDEL combination.

**Current implementation choice** — Use §2 defaults. Keep the §12 controls independent and ball transfer at +1 CC.
