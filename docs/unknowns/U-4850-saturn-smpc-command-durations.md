---
system: saturn
component: "SMPC commands"
question: "When do OREG31, SF and INTBACK interrupts change on hardware relative to dispatch, V-blank, peripheral replies and continue or break requests?"
impact: high
impact_note: "boot sequence, pad reading every frame"
filed_from: "[SMPC](../../crates/top-smpc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4850 — SMPC command durations and INTBACK pass timing

- **Question** — How long from the COMREG write to the command echo and SF
  clear for each command? How do raster phase and internal work affect those
  times? What is the actual optimisation margin and when does each INTBACK
  interrupt or abort occur? What happens on early, overlapping or undefined
  commands?
- **Why it matters** — Boot code polls SF with timeouts. Pad reads can miss
  the next blank if peripheral replies or the host's continue requests run late.
- **What the references say** — [R-09](../research/saturn/smpc.md) gives the
  checked command and device tables. Sega ST-169-R1 pp. 12, 18, 22–34, 36,
  44 and 46 give short-command **minimums** of 30, 40 or 70 µs, a 100 ms
  floor for reset and clock changes and a 320 ms maximum for INTBACK.
  The 300 µs guard after V-blank-in and the roughly 300 µs from INTBACK
  issue to status are separate intervals (pp. 17–19). Collection starts
  at V-blank-out or, after measurement, leaves a 1 ms margin before the
  next V-blank-in. An unfinished collection times out there (official,
  pp. 49–50, 55–57). Exact pass latencies remain open. Mednafen models
  the port transactions, while Ymir schedules reports (single-source
  timings for each model, R-09 M1–M3, Y1–Y2).
- **How it could be settled** — On identified NTSC and PAL boards, timestamp
  COMREG, OREG31, SF, both blank edges and each interrupt against the SH-2
  free-running timer. Use an independent trace across resets and clock
  changes ([U-4851](U-4851-saturn-clock-change-settling.md)). Vary issue
  phase and repeat across an RTC tick. Compare status alone, peripherals
  alone and both, with both OPE settings. Start with two pads, then use
  two populated taps to force a second pass. Delay continue, break or let
  the read time out and record the next frame's start. Probe unsupported
  writes separately from normal timing runs.
- **Current implementation choice** — The board uses 92 periods at 4 MHz
  (23 µs) for processor, sound, CD, NMI and reset-button commands, below
  the published minimums. SETTIME updates the clock after 472 periods,
  SETSMEM takes 326 and SYSRES and both clock changes use 400,000 each.
  INTBACK takes 1,044 to status or 92 to decode without status. Collection
  then depends on blank, handshakes and software, with a 5,000-period
  (1.25 ms) margin when optimised. A request for neither result ends
  without an interrupt. One pending command can wait. Undefined codes
  finish after 92 periods and echo only below `20h` (R-09 T1–T2,
  single-source Mednafen except for the long-command budgets).
