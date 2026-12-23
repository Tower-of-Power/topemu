---
system: channelf
component: "F8 3850 CPU"
question: "What do the undefined 3850 opcodes and INS/OUTS to ports 2 and 3 do?"
impact: low
impact_note: "no released program is known to depend on them"
filed_from: "[F8 processor specification](../../crates/top-f8/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4060 — Undefined 3850 opcodes and ports 2 and 3

**Question** — What do opcodes `2D`–`2F`, the `r = 15` codes (`3F`, `4F`, `5F`, `CF`, `DF`, `EF`, `FF`) and `INS`/`OUTS` with port 2 or 3 (`A2`, `A3`, `B2`, `B3`) execute: which cycles, which ROMC states, which register changes?

**Why it matters** — A program that runs into data, or a protection or test program that uses them on purpose, would diverge. Port numbers 2 and 3 matter for timing: ports 0 and 1 use two short cycles, ports 4 to 15 use two long ones and a short one.

**What the references say** — The *F8 User's Guide* (Table 2-7) and the F3850 data sheet (Table 3) list no instruction for these codes; Table 2-6 says "r = F is not allowed" (official, silent on behaviour). No documentation-class source read describes the result.

**How it could be settled** — A test program on hardware that executes each code with known register contents, then reports the registers and, with a logic analyser on the ROMC lines, the cycle sequence.

**Current implementation choice** — `2D`–`2F` and the `r = 15` codes run as a one-cycle no-operation; `F3850::executing_undefined` lets a debugger flag them. Ports 2 and 3 take the long port sequence of ports 4 to 15, so no device answers them.
