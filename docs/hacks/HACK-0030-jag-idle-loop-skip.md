<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0030 — Atari Jaguar 68000 ROM idle-loop skip

- Status: enhancement (intentional user option, not debt), off by default.
- Component: `top-core::jag` (`HackId::JagIdleLoopSkip`).
- Scope: A prefetched 68000 `BRA.S -2` at a running instruction boundary in the immutable console ROM.
- Behavior: Rules version 1 advances one CPU clock at a time without issuing branch fetches. Other masters continue normally. Recheck the ROM decode and IRQ level at each candidate CPU edge. Trace, a pending exception, a reset or an asserted interrupt takes the ordinary CPU path.
- Hardware expectation: A real 68000 fetches on each branch and contends for the bus. This shortcut changes observable bus timing.
- Integrity policy: Launch-only and bound to state, replay and peer identity. Hardcore, Ranked and Verify refuse it.
- Why it is not debt: the model already issues the fetches of this loop correctly when the option is off. The option trades them for host time on purpose, so no measurement would settle it. A faster exact path (batching that preserves the fetches, bus contention and CPU state at every observable cut) is speed work and would make the option pointless, not wrong.
- Schema: `jag_idle_loop_skip` is declared `EnhancementClass::MachineAltering` whatever its value, so a settings window marks it before a game runs. A running session lists `HACK-0030` and the machine-altering class in its integrity report. The Exact execution profile admits the option and reports it; only the integrity claims refuse it.
- References: [ADR-0035](../adr/0035-atari-jaguar-family.md#session-aware-media-and-machine-options), `crates/top-core/src/jag/machine.rs`, `crates/top-m68000/src/engine.rs`.
- Issue: #2265 (closed: the option stays, reclassified as an enhancement)
