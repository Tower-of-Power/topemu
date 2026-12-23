<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0030 — Atari Jaguar 68000 ROM idle-loop skip

- Status: active, off by default.
- Component: `top-core::jag` (`HackId::JagIdleLoopSkip`).
- Scope: A prefetched 68000 `BRA.S -2` at a running instruction boundary in the immutable console ROM.
- Behavior: Rules version 1 advances one CPU clock at a time without issuing branch fetches. Other masters continue normally. Recheck the ROM decode and IRQ level at each candidate CPU edge. Trace, a pending exception, a reset or an asserted interrupt takes the ordinary CPU path.
- Hardware expectation: A real 68000 fetches on each branch and contends for the bus. This shortcut changes observable bus timing.
- Integrity policy: Launch-only and bound to state, replay and peer identity. Hardcore, Ranked and Verify refuse it.
- Removal criteria: Replace with batching that preserves the fetches, bus contention and CPU state at every observable cut.
- References: [ADR-0035](../adr/0035-atari-jaguar-family.md#session-aware-media-and-machine-options), `crates/top-core/src/jag/machine.rs`, `crates/top-m68000/src/engine.rs`.
- Issue: #2265
