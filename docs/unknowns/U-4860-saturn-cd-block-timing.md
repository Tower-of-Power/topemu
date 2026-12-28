---
system: saturn
component: "CD block drive model"
question: "How do distance, drive state and command overlap affect CR4-to-CMOK and Play-to-first-CSCT latency?"
impact: high
impact_note: "streaming video and audio, loading loops with timeouts"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4860 — CD block seek and command timing

- **Question** — How long does each command take to answer and finish on
  hardware? What happens on a second write before CMOK, and how do direction,
  distance and motor state affect the first data sector?
- **Why it matters** — Streaming software budgets for both command polling
  and the time until a buffer can actually be consumed.
- **What the references say** — Sega gives a 400 ms one-third access figure
  at 2× and command issue limits (official, Overview p. 43, CD p. 29).
  [R-10](../research/saturn/cd-block.md#command-map) separates the response
  from each later HIRQ event. Mednafen charges 84 ticks after dispatch and
  predicts about 116 ms from answer to first CSCT for a fresh zero-distance
  data Play. Ymir uses a seek countdown. Both are single-source models.
- **How it could be settled** — Timestamp the last command word, CMOK,
  completion bits, FAD and first CSCT with an SH-2 timer on a named drive.
  Compare forward and backward seeks around 149/150 frames and longer
  distances, from pause and stop. Test overlapping writes separately.
- **Current implementation choice** — The host interface samples all four
  words on the CR4 word write. Status, hardware information, Abort File, idle End
  Data Transfer, Reset Selector, Set Sector Length and Get Copy Error take
  84 model ticks after the command processor is free. Abort File occupies it for
  another 120 ticks, with EFLS halfway through. A command written in this
  window keeps its sampled words and waits for the remaining ticks. A second
  write cannot replace the sampled request or queue another.
  The CD block starts at the ready signature. The delay from power to
  signature has not been measured. Reset Selector occupies the command
  processor for another 150, 300 or 400 ticks as in R-10. The reference
  delays some group resets for an overlapping device-connection query.
  That overlap remains open. Resident data reads use the R-10 FAD seek
  estimate. The model combines startup, acquisition and staging into one
  deadline and exposes the target immediately. Plain initialization and
  seek-to-pause use one double-speed sector period. Intermediate pickup reports,
  the pause transition and command overlap during software reset still
  need measurement.
