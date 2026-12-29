---
system: arcade
component: "ST-V 315-5838 and 317 bank selection"
question: "Which writes latch a source bank and how do partial writes, boundary crossings and reads in another bank affect each variant?"
impact: high
impact_note: "DecAthlete and photo board transfer ordering"
filed_from: "[ST-V study](../research/stv/README.md) §6"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6053 — ST-V 315-5838 and 317 bank selection

**Question.** Which writes latch a source bank and how do partial writes,
boundary crossings and reads in another bank affect each variant?

**Why it matters.** If the latest read selects the source, a device shared
across three apertures behaves differently from one selected by writes
alone.

**Evidence** ([source key](../research/stv/README.md#references))

M 991–1046,1420–1424 and Q 42–60,200–231,280–288 (single-source) distinguish
the last write bank from the raw read aperture. They imply 8 MiB wrapping
and per-halfword output. No independent latency or partial-write evidence is
available.

**How to settle it.** Observe bank enables, byte strobes and wait edges
during service transfers on both DecAthlete revisions and a named 317 board.
Compare split writes, ordinary ROM-window writes, boundary fetches and
differing read apertures.

**Current choice.** No ST-V driver yet. Keep a single device per cart with
independent bank, source position and table cursors. Use M’s bank selection
provisionally and qualify each variant separately.
