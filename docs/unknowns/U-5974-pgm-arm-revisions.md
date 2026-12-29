---
system: arcade
component: "PGM IGS027A reset and revision identity"
question: "Which internal revision, reset-visible window and clock belong to each physical board and territory?"
impact: high
impact_note: "A full-size file can belong to a different chip. A missing executable prefix prevents authentic reset."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5974 — PGM IGS027A reset and revision identity

**Question** — Which internal revision, reset-visible window and clock belong to each physical board and territory?

**Why it matters** — A full-size file can belong to a different chip. A missing executable prefix prevents authentic reset.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
D:2039–2073,3280–3341,3687,3718–3758,4013–4026,4491–4502,4523–4534 records conflicting, inferred, incomplete and substituted images. A1:163–172, A2:128–156 and A3:147–156 map 16 KiB.

**How it could be settled** — Cross-check manufacturer documentation, PCB and oscillator markings and verified archival provenance by hash. Compare cold-start timing on matching boards. Keep unreadable ranges explicitly missing.

**Current implementation choice** — No PGM implementation yet.
Require complete matching resources for commercial LLE. Keep externally supplied memories distinct from the internal fetch window.
