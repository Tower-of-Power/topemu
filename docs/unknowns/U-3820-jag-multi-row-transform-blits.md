---
system: jag
component: "Presentation enhancements"
question: "How much software rotates or scales a whole image with one multi-row blitter command, or scales sprites with the Object Processor?"
impact: low
impact_note: "decides whether the Jaguar enhancements are worth building"
filed_from: "[Jaguar presentation enhancements](../research/jag-presentation-enhancements.md) (issue #809)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3820 — Use of multi-row transform blits and scaled objects

- **Question** — How much software draws a rotated or scaled image with one blitter command of several rows? How much scales sprites with type 1 objects? How much issues one command per row instead?
- **Why it matters** — Only a multi-row command and a scaled object give a finer renderer enough information. A command per row does not.
- **What the references say** — The [blitter specification](../../crates/top-tom/src/blitter.rs), notes 5 and 6, shows that one command can do it, and the [Object Processor specification](../../crates/top-tom/src/op.rs), note 4, defines scaled objects (`official`). No source in this repository counts how often software does.
- **How it could be settled** — Run recorded sessions with the debugger's blit log and object views. Count, for each program, scaled objects, multi-row commands with a fractional source step, and one-row commands of the same kind, with the displayed pixels each one covers.
- **Current implementation choice** — Offer 2× and 4× Object Processor rendering only on fields with scaled objects. Keep the blitter native pending measurements from recorded sessions. Synthetic scenes establish eligibility and correctness only.
