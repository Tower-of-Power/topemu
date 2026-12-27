---
system: gamecom
component: "SM8521 UART sampling"
question: "Which timer matches sample RxDB, how long does the cable delay an edge, and which byte survives overrun?"
impact: medium
impact_note: "phase offsets, unequal rates and back-to-back frames"
filed_from: "[Game.com bench link](../../crates/top-gamecom/src/link.rs) (#2907)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4456 — Game.com UART sample phase and error handling

- **Question** — How does a change on the wire line up with a receiver
  match, and which data and flags remain after invalid or unread frames?
  The connector wiring and title protocols are separate questions in U-4455.
- **Why it matters** — A delay near a sampling instant can change a bit,
  produce a false start or move the interrupt. A slow reader can miss a byte.
- **What the references say** — Sharp's SM8521 data sheet, pp. 31 and
  47–50 (official), describes the timer divider, formats, flags and shared
  interrupt. It does not establish a console-to-console propagation delay,
  the exact sample phase or which byte survives overrun. The serial port
  survey in `docs/research/gamecom/README.md:208-215` has no measurements.
- **How it could be settled** — Drive a test receiver with a timed pattern,
  moving start, parity and stop transitions one timer match at a time.
  Trace both pins, the interrupt, URTS and URTR. Send two different bytes
  without reading the first and repeat with two stops and a bad second stop.
- **Current implementation choice** — The bench uses a one-tick delay
  (ADR-0040 §2.7 C4). The UART counts the first low match as one, verifies
  start at match 16 and samples every 32 matches through the first stop.
  It keeps the first unread byte, latches errors until a status read and
  requests the UART interrupt on completion, including an erroneous frame.
  These timing and overrun choices are inferred.
