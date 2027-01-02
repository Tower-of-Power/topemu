---
system: ngcd
component: "CD data transport"
question: "Which decoder slot delivers the first data sector after PLAY or RESUME?"
impact: high
impact_note: "A missed decoder notification can corrupt a sequential load."
filed_from: "[CDZ PAUSE/RESUME sector loss](https://github.com/Tower-of-Power/topemu/issues/5165)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0755 — Data start phase after PLAY and RESUME

- **Question** — Does the drive retain the data divider phase or start a new
  period on accepting PLAY, Move to track or RESUME? Which sector completes if
  PAUSE coincides with the decoder interrupt? The question covers the CDZ
  (150/s) and the front and top loaders (75/s).
- **Why it matters** — Two 150 Hz periods, or one 75 Hz period, fit in one
  64 Hz idle exchange. Replaying two at the command leaves only the last
  HEAD/PT and one IRQ visible. Replaying one puts the next sector less than a
  period behind it. Issue #5463 reports a sector lost after PLAY on the CDZ.
  Issue #5165 reports a one-sector gap that shifts with the guest workload
  (single-source, emulator observation).
- **What the references say** — The [drive spec](../../crates/top-core/src/ngcd/drive.rs)
  §1.2 records agreement on suspending position and decode during PAUSE
  (consensus). Section 3 describes the shared elapsed-time divider
  (single-source, Geolith). Neither establishes the physical start edge.
  [U-0722](U-0722-decoder-irq-lifetime.md) separately covers IRQ lifetime.
- **How it could be settled** — Read numbered Mode 1 sectors on a CDZ and on
  a front or top loader. Sweep the final PAUSE nibble around decoder INT and
  the final PLAY and RESUME nibbles across an idle exchange. Capture the serial clock, decoder INT, board IRQ,
  HEAD/PT, STAT3 and transferred sector number on a common timebase.
- **Current implementation choice** — A due sector precedes a coincident
  PAUSE. On every board, a command that starts an unpaced data stream keeps
  the communication phase and delivers the first sector on the first data slot
  strictly after the command. Normal overwrite rules apply thereafter.
