---
system: channelf
component: "F8 3850 CPU"
question: "How long is the ROMC 10 cycle of an interrupt acknowledge, and when is INT REQ sampled?"
impact: medium
impact_note: "matters only to cartridges that use the interrupt line; the console itself has none"
filed_from: "[F8 processor specification](../../crates/top-f8/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4062 — Interrupt acknowledge: freeze cycle length and sample instant

**Question** — When the CPU acknowledges an interrupt, is the cycle that carries ROMC state 10 short (4 clock periods) or long (6)? Does it replace the closing fetch of the interrupted instruction exactly, also for `DS`, whose fetch is long? At which instant of which cycle is INT REQ sampled?

**Why it matters** — It fixes the latency and the exact length of an interrupt entry. The console wires no interrupt source, but the line reaches the cartridge connector and a cartridge 3853 has a timer.

**What the references say** — The *F8 User's Guide* disagrees with itself: Table 2-5 lists state 10 as long, and so does Table 5 of the 1982 *F3850* data sheet; Figs. 3-11 and 3-12 draw it as a short cycle in the slot of the fetch, followed by `1C`, `0F`, `13`, `00`; Table 2-7 starts the interrupt row at `1C` (official, inconsistent). The figures show the request passing through a synchronising flip-flop, the interrupt flip-flop and the service request, all clocked by WRITE, before INT REQ falls; the devices model that part.

**How it could be settled** — A logic-analyser capture of ROMC, WRITE and INT REQ around an acknowledge, with a one-cycle and a multi-cycle instruction interrupted.

**Current implementation choice** — State 10 takes the slot of the closing fetch as a short cycle (22 clock periods for the rest of the sequence), and the decision uses the INT REQ level sampled at the end of the previous cycle.
