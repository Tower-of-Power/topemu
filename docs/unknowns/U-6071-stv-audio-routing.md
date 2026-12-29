---
system: arcade
component: "ST-V Line, speaker and RAX audio routing"
question: "Where are SCSP stereo channels summed, at what gains, and how does the Acclaim RAX output reach the cabinet?"
impact: medium
impact_note: "Stereo separation, mono balance and auxiliary audio"
filed_from: "[ST-V study](../research/stv/README.md) §7"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6071 — ST-V Line, speaker and RAX audio routing

**Question.** Where are SCSP stereo channels summed, at what gains, and how
does the Acclaim RAX output reach the cabinet?

**Why it matters.** A downstream mono mix has different clipping and volume
behaviour from a signal returned through the SCSP effects path.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 2,4 (official) locates CN24, VR1 and the speaker pair. M
786–798,1273–1280,1362–1384,3044–3049 (single-source) has two normal outputs
and an auxiliary sound board. It does not establish analog gains or the
physical return.

**How to settle it.** Use separate synthetic left, right and opposite-phase
tones. Measure line and loaded speaker levels across volume settings. On a
RAX cabinet trace the return and repeat with SCSP muted and effects
bypassed.

**Current choice.** No ST-V driver yet. Preserve stereo through the board
output. Treat the cabinet mix separately and defer RAX routing until
measured.
