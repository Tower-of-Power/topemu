---
system: arcade
component: "PGM V3021 calendar"
question: "What week convention, year rollover and backup state does the fitted V3021 retain?"
impact: medium
impact_note: "Calendar diagnostics and long-lived settings depend on consistent reads across power cycles."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5943 — PGM V3021 calendar

**Question** — What week convention, year rollover and backup state does the fitted V3021 retain?

**Why it matters** — Calendar diagnostics and long-lived settings depend on consistent reads across power cycles.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
R:123–132,197–268,289–344 models BCD transfers and change flags with provisional week handling. D:107–193,336 identifies the device and lane.

**How it could be settled** — Use a disposable test setup to set dates around week, leap-day and year boundaries. Snapshot before and after rollover and a controlled main-power interruption.

**Current implementation choice** — No PGM implementation yet.
Keep emulated time, snapshot and serial state distinct. Treat week and backup semantics as provisional.
