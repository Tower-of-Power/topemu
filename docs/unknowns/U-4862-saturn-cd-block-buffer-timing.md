---
system: saturn
component: "CD block buffer"
question: "When do the partition count, CSCT and BFUL change relative to the drive report, and how soon does reading resume?"
impact: high
impact_note: "streaming of video and sound"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4862 — Time from a disc sector to the CD block buffer

- **Question** — What separates the sector read, partition update, CSCT,
  BFUL and visible pause? How long from freeing space to the next sector?
- **Why it matters** — Streaming code needs to know which sectors it can
  fetch and how much data remains when the drive restarts.
- **What the references say** — During PLAY the reported FAD is in flight.
  The preceding retained sector is available. CSCT includes discards.
  Full pauses reading with BFUL and space permits automatic restart. System
  reservations can also yield a free count of zero (official, CD pp. 28,
  38, 52, 92 and Bulletin #8 corrections to pp. 37–38).
  [R-10](../research/saturn/cd-block.md#reports-and-sector-visibility)
  records Mednafen's one-sector staging and same-step CSCT and BFUL on
  filling the pool. Ymir checks for exhaustion before the next insertion
  and omits CSCT on discard (single-source models).
- **How it could be settled** — On a console, timestamp SCDQ, CSCT, BFUL,
  reported FAD and sampled partition counts. Repeat with a disconnected
  output. Fill the pool in mid-range, release one sector at different
  phases and identify the first retained FAD and restart delay.
- **Current implementation choice** — During FAD play the command model
  publishes the next FAD and CSCT together, also latching BFUL on the
  last insertion. Immutable sectors are referenced by FAD.
  The precise delay before pause and restart still needs a hardware trace.

## File reads

The file command model covers the root directory and contiguous 2048-byte
data sectors. The interaction of abort, full partitions, overlapping
directory and information transfers, and interleaved XA extents needs
console traces. Test a read starting at sector one of a two-sector file,
then repeat with alternating file numbers and compare the reported FAD,
retained blocks, CSCT and EFLS. Record the status for an offset beyond
the extent and an ID outside the loaded range. The current model rejects
these requests and waits on a directory change during an information
transfer. See [file commands](../../crates/top-cdblock/src/files.rs).
