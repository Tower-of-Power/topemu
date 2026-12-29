---
system: arcade
component: "System 573 cassette population"
question: "Which original cassette revisions actually carry an X76F100 and how is the ID device wired on those units?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6032 — System 573 cassette population

- **Question** — Which original cassette revisions actually carry an X76F100 and how is the ID device wired on those units?
- **Why it matters** — A misidentified device changes persistent geometry and startup behaviour.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. K 1444–1456 questions production use. E 171–264 and D 2673–2723,3066–3072 model configurations with this part, with or without a DS2401.
- **How it could be settled** — Document package markings, board revision and unpowered pin continuity for original install and game cassettes. Compare only device presence and normal reset timing.
- **Current implementation choice** — No driver yet. Record the declared type as provisional. Require a verified population before attaching writable media.
