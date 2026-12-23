---
system: md
component: "Activator"
question: "What are the sensor order, acknowledge delay, sampling point and undriven levels of the Activator?"
impact: low
impact_note: "software written for the sixteen sensors"
filed_from: "[Activator specification](../../crates/top-io/src/activator.rs) (issue #158)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3655 — Activator wire details

- **Question** — Which beam appears on which pin in each of the four groups? How long after a D0
  edge does D1 follow? Are the sensors latched, and when? What do TR and TL read during the ID, and
  TH and D0 while the console does not drive them? Does a D0 edge count while TH is high, and what
  follows the fourth group?
- **Why it matters** — A wrong order makes a game see the wrong panel or beam. The other points
  matter only to software with unusual timing.
- **What the references say** — One emulator and its author's protocol notes put two neighbouring
  panels in each group, low beam before high beam (`single-source`). Comments in the same emulator
  file, and labels in an independent disassembly of the demonstration ROM, suggest all low beams
  and then all high beams. The emulator has no delay, reads the sensors live, holds the last group
  and returns 0 on undriven pins. The demonstration ROM polls D1 with a bounded retry count. No
  hardware document or measurement was found.
- **How it could be settled** — Break one beam at a time on a real unit and log the four groups,
  with a logic analyser on D0 and D1. A game with sixteen-sensor support also shows the order: each
  panel has a known action in its manual.
- **Current implementation choice** — Neighbouring panels, low beam first; acknowledge at once;
  live sensors; the last group holds; TR and TL low during the ID; TH and D0 open.
