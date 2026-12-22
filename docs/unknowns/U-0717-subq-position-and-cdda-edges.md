---
system: ngcd
component: "Sub-Q and CD-DA edges"
question: "Is report 1 relative Q per board, and what are index, lead-out and audio phases at pause, resume, scan and track change?"
impact: medium
impact_note: "CD player display and game timing"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0717 — subq position and cdda edges

- **Question** — Does report 1 return relative Q on each board, and what are the index, lead-out and audio sample phases at pause, resume, scan and track changes?
- **Why it matters** — The BIOS CD player uses these reports to display time, jump tracks and restart audio. Games can also use them.
- **What the references say** — `ref: geolith@b165a0d:src/geo_cd.c:383-430,551-587,1840-1865` returns absolute MSF twice and resumes a selected stream at a sector boundary (single-source (Geolith)). `ref: neocd_libretro@b1e04c7:src/cdromcontroller.cpp:75-114,249-289` returns relative time, including INDEX 00 countdown, and resumes at the retained position even after Stop (single-source (NeoCD)).
- **How it could be settled** — Make an audio disc with frame-coded sample values and known pregaps and indices. Capture command packets, audio output and sector transitions against the same timestamp base.
- **Current implementation choice** — Use the Geolith query and sector-resume baseline. For CDZ audio-only playback after Stop, follow NeoCD and restart at the retained drive LBA (single-source (NeoCD), with the stock CDZ player as behavioural evidence). Bound lead-out and preserve the Geolith mixer cursor on scan. Protection-sensitive index policy is specified separately.

**CDZ follow-up (single-source emulator trace).** With TOP-SPD on Tower
of Power `cf98fe66` and the three-track audio disc in
the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.4 (`crates/top-core/src/ngcd/drive.rs`), recognition ended with
two Stops at fields 1515 and 1516. Selecting Play at field 1880 sent
`$70` repeatedly through field 2079. The old drive model followed
Geolith and replied idle each time because Stop had cleared the stream.
The prior discussion review
records the sequence and the Front/Top player's `$B0` path. A hardware
capture could settle the exact restart phase and the meaning of the
intervening packets (`$02`, `$13` through `$63`, `$E2`).

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
