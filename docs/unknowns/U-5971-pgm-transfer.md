---
system: arcade
component: "PGM IGS022 and IGS028 transfers"
question: "When are shared writes observable, ready asserted and errors latched during reset or an active command?"
impact: high
impact_note: "Instant completion can hide polling and corrupt overlapping CPU transfers."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5971 — PGM IGS022 and IGS028 transfers

**Question** — When are shared writes observable, ready asserted and errors latched during reset or an active command?

**Why it matters** — Instant completion can hide polling and corrupt overlapping CPU transfers.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
J22:74–112,316–409 models reset and command transfers. C22:353–450 and C28:190–224 infer different handshakes. J28:5–27 documents incomplete coverage.

**How it could be settled** — On labelled boards observe shared SRAM enables, request, ready and error pins during ordinary self-test. Compare transfer length against elapsed cycles and first visible destination write.

**Current implementation choice** — No PGM implementation yet.
Separate command capture, transfer progress and completion. Keep unsupported operations explicit until the behaviour is established.
