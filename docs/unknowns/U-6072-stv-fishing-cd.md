---
system: arcade
component: "ST-V Sport Fishing 2 expansion path"
question: "Which CS2 registers, interrupts, MPEG timing and audio paths does the fishing controller share with retail Saturn?"
impact: medium
impact_note: "Disc-assisted cabinet boot and playback"
filed_from: "[ST-V study](../research/stv/README.md) §7"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6072 — ST-V Sport Fishing 2 expansion path

**Question.** Which CS2 registers, interrupts, MPEG timing and audio paths
does the fishing controller share with retail Saturn?

**Why it matters.** Reusing a retail drive unconditionally could introduce a
nonexistent interrupt on standard boards or omit a video handshake on the
fishing variant.

**Evidence** ([source key](../research/stv/README.md#references))

M 1112–1116,1321–1331,3120–3179,4488–4490 (single-source) identifies the
controller, MPEG board, drive and special firmware, with disc audio sent to
SCSP. T’s CD study covers the retail assembly only.

**How to settle it.** Identify all daughterboard revisions. Compare CS2
selects, interrupt timing, field synchronization and audio clocks through
power-on, tray empty, seek and playback. Compare command timing with the
retail baseline without recording media payloads.

**Current choice.** No ST-V driver yet. Keep CS2 vacant on ordinary boards.
Require an explicit fishing expansion and independent evidence before
enabling retail controller behaviour there.
