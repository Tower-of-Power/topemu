---
system: saturn
component: "SCU DSP"
question: "Does SCU DSP overflow persist across arithmetic, and how do reserved words, parallel writes, program DMA and running control accesses interact?"
impact: medium
impact_note: "titles that use the DSP for geometry or decompression"
filed_from: "[SCU DSP](../../crates/top-scu/src/dsp.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4832 — SCU DSP flag rules, undefined words and control-port writes

- **Question** — Does a non-overflowing add clear V? Which parallel write wins, how does class `01` advance PC, and what happens when pause, step, load, program DMA or a control read coincides with execution?
- **Why it matters** — Geometry programs depend on RAM counters, branch flags and the next fetched word. A poll can change the interrupt being observed.
- **What the references say** — [R-07, per-operation flag table and execution rules](../research/saturn/scu.md#dsp-flags) narrows S, Z and C to the result width and shifted bits (official and consensus M5, Y3, F3). Mednafen, Ymir and MiSTer latch signed overflow until read despite the wording of ST-097 pp. 97–99. ST-210 items 26 and 36 require E clear before restart and warn that a running read can lose the interrupt (official). Mednafen accepts a running PC load and gives D1 precedence over X. Ymir rejects an unpaused running load and protects X (single-source per model, M5, M8, Y3, Y6). Program RAM visibility and BTM at zero are also disputed.
- **How it could be settled** — Run the overflow pair in R-07 and read PPAF twice after END. Use distinct RX and P values for colliding writes, an odd CT for a same-bank store and a marker after a reserved word. Observe the first marker after a program load with a nonzero PC. Compare ENDI counts with no polling, one timed read, and a restart without clearing E. Test EP, PR, ES and LE alone before combined writes.
- **Current implementation choice** — `crates/top-scu/src/exec.rs` latches signed overflow in `V` on `ADD`, `SUB` and `AD2` until cleared by a `PPAF` read, decrements `LOP` from `0` to `FFFh` without branching on `BTM`, suppresses a D1 store into a data RAM bank read in parallel (including D1 self-bank moves, along with its own counter increment), supplies `FFFF_FFFFh` for unused D1 sources, lets D1 win over X on `RX`/`P` writes, ignores undefined class `01` words and starts program DMA at word zero. `crates/top-scu/src/dsp.rs` clears `V` and `E` on `PPAF` read, reports `EX` clear while paused, gives `EP` precedence over `PR` and bypasses `EX`/`ES` on pause writes, gates both `ES` and `LE` on not actively running, blocks running `PPD`/`PDD` writes, returns all ones on running `PDD` reads and still accepts `PDA`.
