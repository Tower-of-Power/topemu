---
system: ngcd
component: "CDZ data transport"
question: "Which decoder slot delivers the first retained data sector after CDZ RESUME?"
impact: high
impact_note: "A missed decoder notification can corrupt a sequential load."
filed_from: "[CDZ PAUSE/RESUME sector loss](https://github.com/Tower-of-Power/topemu/issues/5165)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0755 — CDZ data restart phase after PAUSE

- **Question** — Does the CDZ retain the data divider phase or start a new
  period on accepting RESUME? Which sector completes if PAUSE coincides with
  the decoder interrupt?
- **Why it matters** — Two 150 Hz periods fit in one 64 Hz idle exchange.
  Replaying both on RESUME leaves only the last HEAD/PT and one IRQ visible.
  Issue #5165 reports a one-sector gap that shifts with the guest workload
  (single-source, emulator observation).
- **What the references say** — The [drive spec](../../crates/top-core/src/ngcd/drive.rs)
  §1.2 records agreement on suspending position and decode during PAUSE
  (consensus). Section 3 describes the shared elapsed-time divider
  (single-source, Geolith). Neither establishes the physical CDZ restart edge.
  [U-0722](U-0722-decoder-irq-lifetime.md) separately covers IRQ lifetime.
- **How it could be settled** — Read numbered Mode 1 sectors on a CDZ.
  Sweep the final PAUSE nibble around decoder INT and the final RESUME nibble
  across an idle exchange. Capture the serial clock, decoder INT, board IRQ,
  HEAD/PT, STAT3 and transferred sector number on a common timebase.
- **Current implementation choice** — A due sector precedes a coincident
  PAUSE. On unpaced CDZ RESUME, keep the communication phase and deliver the
  retained sector on the first future data slot. Normal overwrite rules apply
  thereafter.
