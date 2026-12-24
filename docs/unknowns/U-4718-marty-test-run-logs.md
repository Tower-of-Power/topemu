---
system: marty
component: "Test programs"
question: "Is there a run log of the fmtowns-tests discs on a real console that shows the values the discs expect?"
impact: medium
impact_note: "raises the console timing from single-source to hw-measured"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4718 — Run logs behind the console test discs

**Question** — Is there a run log of the `fmtowns-tests` discs on a real console that shows the values the discs expect?

**Why it matters** — Most console timing in the research comes from these ranges: bus loops, field length, sprite rate, CD answers, port access times.

**What the references say** — The author states that disc 5 checks every result against what a Marty 2 measured (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0:README.md`), `single-source`. The repository and its releases hold no log. The reference emulator has the same author, so it is not a second voice.

**How it could be settled** — A published log, or a run on a console. The discs show their raw records as QR codes that can be photographed and archived.

**Current implementation choice** — The ranges are the contract, labelled `single-source (FMT)`, and the tests that cover them carry that tag.
